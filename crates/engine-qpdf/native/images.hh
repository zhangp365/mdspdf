// Included by bridge.cc so every entry point uses the same exception boundary.
#include <qpdf/Pipeline.hh>
#include <fstream>
#include <iomanip>

namespace {
namespace images {
constexpr uint64_t max_bytes = 1024ULL * 1024 * 1024;
struct ResourceLimit : std::runtime_error { using std::runtime_error::runtime_error; };

std::filesystem::path fs_path(std::string const& s) {
    return std::filesystem::path(std::u8string(s.begin(), s.end()));
}

std::string text(JSON value) {
    std::string s;
    if (!value.getString(s)) throw std::invalid_argument("expected string");
    return s;
}

uint64_t number(JSON value) {
    std::string s;
    if (!value.getNumber(s)) throw std::invalid_argument("expected number");
    return std::stoull(s);
}

class LimitedFile final : public Pipeline {
    std::ofstream file;
    uint64_t limit;
    uint64_t size = 0;
    uint64_t& total;
  public:
    LimitedFile(std::filesystem::path const& path, uint64_t limit, uint64_t& total) :
        Pipeline("image output", nullptr), file(path, std::ios::binary), limit(limit), total(total) {
        if (!file) throw std::runtime_error("cannot create image file");
    }
    void write(unsigned char const* data, size_t len) override {
        if (len > limit - size) throw std::runtime_error("invalid_pixel_data:stream_too_large");
        if (len > max_bytes - total) throw ResourceLimit("image byte quota exceeded");
        file.write(reinterpret_cast<char const*>(data), len);
        if (!file) throw std::runtime_error("cannot write image file");
        size += len;
        total += len;
    }
    void finish() override { file.flush(); }
};

std::vector<std::string> filters(Object dict) {
    std::vector<std::string> result;
    auto value = dict.getKey("/Filter");
    if (value.isName()) result.push_back(value.getName());
    else if (value.isArray()) {
        for (int i = 0; i < value.getArrayNItems(); ++i) result.push_back(value.getArrayItem(i).getName());
    }
    return result;
}

void dump(Object image, std::filesystem::path const& path, uint64_t limit,
          uint64_t& total, qpdf_stream_decode_level_e level) {
    LimitedFile file(path, limit, total);
    bool attempted = false;
    if (!image.pipeStreamData(&file, &attempted, 0, level, true)) {
        throw std::runtime_error("unsupported_filter:decode_failed");
    }
}

struct Color {
    std::string name;
    int channels;
    JSON palette = JSON::makeArray();
};

Color color(Object space, Object resources, unsigned depth = 0) {
    if (depth > 8) throw std::runtime_error("unsupported_color:recursive");
    if (space.isName()) {
        auto name = space.getName();
        if (name == "/DeviceGray" || name == "/G") return {"gray", 1};
        if (name == "/DeviceRGB" || name == "/RGB") return {"rgb", 3};
        if (name == "/DeviceCMYK" || name == "/CMYK") return {"cmyk", 4};
        auto resolved = resources.getKeyIfDict("/ColorSpace").getKeyIfDict(name);
        if (!resolved.isNull()) return color(resolved, resources, depth+1);
        throw std::runtime_error("unsupported_color:" + name.substr(1));
    }
    if (space.isArray() && space.getArrayNItems() >= 2) {
        auto name = space.getArrayItem(0).getName();
        if (name == "/ICCBased") {
            auto n = space.getArrayItem(1).getDict().getKey("/N").getIntValue();
            if (n == 1 || n == 3) return {n == 1 ? "gray" : "rgb", static_cast<int>(n)};
        }
        if (name == "/Indexed" && space.getArrayNItems() == 4) {
            auto base = color(space.getArrayItem(1), resources, depth+1);
            if (base.name == "indexed") throw std::runtime_error("unsupported_color:nested_indexed");
            auto lookup = space.getArrayItem(3);
            std::string bytes;
            if (lookup.isString()) bytes = lookup.getStringValue();
            else if (lookup.isStream()) {
                auto buffer = lookup.getStreamData();
                if (buffer->getSize() > 1024) throw std::runtime_error("invalid_palette");
                bytes.assign(reinterpret_cast<char const*>(buffer->getBuffer()), buffer->getSize());
            }
            auto entries = space.getArrayItem(2).getIntValue() + 1;
            if (entries < 1 || entries > 256 || bytes.size() < static_cast<size_t>(entries * base.channels)) throw std::runtime_error("invalid_palette");
            Color result{"indexed", 1};
            for (int64_t i = 0; i < entries; ++i) {
                auto sample = [&](int c) {return static_cast<unsigned char>(bytes[i*base.channels+c]);};
                for (int c = 0; c < 3; ++c) {
                    int v = base.name == "gray" ? sample(0) : sample(c);
                    if (base.name == "cmyk") v = 255 - std::min(255, v + sample(3));
                    result.palette.addArrayElement(JSON::makeInt(v));
                }
            }
            return result;
        }
        throw std::runtime_error("unsupported_color:" + name.substr(1));
    }
    throw std::runtime_error("unsupported_color:missing");
}

struct Image {
    Object object;
    Object resources;
    std::vector<uint32_t> pages;
    std::string id;
};

JSON pages_json(Image const& image) {
    JSON result = JSON::makeArray();
    for (auto p : image.pages) result.addArrayElement(JSON::makeInt(p));
    return result;
}

std::vector<Image> enumerate(QPDF& pdf, JSON selected) {
    auto pages = QPDFPageDocumentHelper(pdf).getAllPages();
    std::vector<Image> result;
    std::map<QPDFObjGen, size_t> seen;
    selected.forEachArrayItem([&](JSON n) {
        auto p = number(n);
        if (p == 0 || p > pages.size()) throw std::invalid_argument("invalid image page");
        auto resources = pages[p-1].getAttribute("/Resources", false);
        std::vector<std::pair<Object,Object>> resource_context;
        auto remember = [&](Object r) {
            auto objects = r.getKeyIfDict("/XObject");
            if (objects.isDictionary()) resource_context.emplace_back(objects,r);
        };
        remember(resources);
        pages[p-1].forEachFormXObject(true, [&](Object& form, Object&, std::string const&) {
            remember(form.getDict().getKey("/Resources"));
        });
        pages[p-1].forEachXObject(true, [&](Object& object, Object& objects, std::string const&) {
            auto context = std::find_if(resource_context.begin(),resource_context.end(),[&](auto const& item) {return objects.isSameObjectAs(item.first);});
            auto local_resources = context == resource_context.end() ? resources : context->second;
            auto identity = object.getObjGen();
            auto found = seen.find(identity);
            if (found == seen.end()) {
                if (result.size() >= 10000) throw ResourceLimit("image count quota exceeded");
                seen.emplace(identity, result.size());
                auto id = identity.unparse();
                std::replace(id.begin(),id.end(),',',' ');
                result.push_back({object, local_resources, {static_cast<uint32_t>(p)}, id});
            } else {
                auto& used = result[found->second].pages;
                if (used.back() != p) used.push_back(static_cast<uint32_t>(p));
            }
        }, [](Object object) {return object.isImage(false);});
    });
    return result;
}

void soft_mask(Object dict, JSON& entry, std::filesystem::path const& dir,
               std::string const& stem, int64_t width, int64_t height, uint64_t& total) {
    auto mask = dict.getKey("/SMask");
    if (mask.isNull() || mask.isNameAndEquals("/None")) return;
    auto m = mask.isStream() ? mask.getDict() : Object::newNull();
    if (!mask.isStream() || m.getKeyIfDict("/Width").getIntValue() != width ||
        m.getKeyIfDict("/Height").getIntValue() != height ||
        m.getKeyIfDict("/BitsPerComponent").getIntValue() != 8 ||
        !m.getKeyIfDict("/ColorSpace").isNameAndEquals("/DeviceGray") || !m.getKeyIfDict("/Decode").isNull()) {
        entry.addDictionaryMember("mask_warning", JSON::makeString("unsupported_soft_mask"));
        return;
    }
    auto name = stem + ".alpha";
    try {
        dump(mask, dir / name, width*height, total, qpdf_dl_specialized);
        entry.addDictionaryMember("alpha", JSON::makeString(name));
    } catch (ResourceLimit const&) {throw;}
    catch (std::exception const&) {
        entry.addDictionaryMember("mask_warning", JSON::makeString("invalid_soft_mask"));
    }
}

JSON extract_one(Image const& image, std::filesystem::path const& dir,
                 std::string const& stem, uint64_t max_pixels, uint64_t& total) {
    auto dict = image.object.getDict();
    auto width = dict.getKey("/Width").getIntValue();
    auto height = dict.getKey("/Height").getIntValue();
    if (width <= 0 || height <= 0 || static_cast<uint64_t>(width) > max_pixels / static_cast<uint64_t>(height)) throw std::runtime_error("pixel_limit");
    if (dict.getKey("/ImageMask").isBool() && dict.getKey("/ImageMask").getBoolValue()) throw std::runtime_error("unsupported:ImageMask");
    auto fs = filters(dict);
    for (auto const& f : fs) {
        if (f == "/JPXDecode" || f == "/JBIG2Decode" || f == "/CCITTFaxDecode") throw std::runtime_error("unsupported_filter:" + f.substr(1));
    }
    JSON result = JSON::makeDictionary();
    result.addDictionaryMember("pages", pages_json(image));
    result.addDictionaryMember("object", JSON::makeString(image.id));
    result.addDictionaryMember("width", JSON::makeInt(width));
    result.addDictionaryMember("height", JSON::makeInt(height));
    bool jpeg = !fs.empty() && fs.back() == "/DCTDecode";
    auto mask = dict.getKey("/SMask");
    bool has_mask = !mask.isNull() && !mask.isNameAndEquals("/None");
    if (jpeg && !has_mask) {
        auto name = stem + ".jpg";
        dump(image.object, dir / name, max_bytes, total, qpdf_dl_specialized);
        result.addDictionaryMember("file", JSON::makeString(name));
        result.addDictionaryMember("format", JSON::makeString("jpg"));
        return result;
    }
    auto bits = dict.getKey("/BitsPerComponent").getIntValue();
    if (bits != 1 && bits != 2 && bits != 4 && bits != 8 && bits != 16) throw std::runtime_error("unsupported_bit_depth");
    auto space = color(dict.getKey("/ColorSpace"), image.resources);
    result.addDictionaryMember("color", JSON::makeString(space.name));
    result.addDictionaryMember("channels", JSON::makeInt(space.channels));
    result.addDictionaryMember("bits", JSON::makeInt(bits));
    result.addDictionaryMember("palette", space.palette);
    JSON decode = JSON::makeArray();
    auto values = dict.getKey("/Decode");
    if (values.isArray()) for (int i=0; i<values.getArrayNItems(); ++i) decode.addArrayElement(JSON::makeNumber(values.getArrayItem(i).unparse()));
    result.addDictionaryMember("decode", decode);
    auto name = stem + ".raw";
    auto bytes = ((static_cast<uint64_t>(width)*space.channels*bits+7)/8)*height;
    dump(image.object, dir / name, bytes, total, jpeg ? qpdf_dl_all : qpdf_dl_specialized);
    result.addDictionaryMember("file", JSON::makeString(name));
    result.addDictionaryMember("format", JSON::makeString("raw"));
    soft_mask(dict, result, dir, stem, width, height, total);
    return result;
}

JSON extract(JSON config, char const* password) {
    QPDF pdf;
    pdf.setSuppressWarnings(true);
    auto filename = text(config.getDictItem("input"));
    pdf.processFile(filename.c_str(), password);
    auto dir = fs_path(text(config.getDictItem("staging_dir")));
    auto max_pixels = number(config.getDictItem("max_pixels"));
    auto all = enumerate(pdf, config.getDictItem("pages"));
    JSON extracted = JSON::makeArray();
    JSON skipped = JSON::makeArray();
    std::map<uint32_t, unsigned> counts;
    uint64_t total = 0;
    for (auto const& image : all) {
        std::ostringstream name;
        auto first = image.pages.front();
        name << 'p' << std::setfill('0') << std::setw(4) << first << '-' << std::setw(2) << ++counts[first];
        try { extracted.addArrayElement(extract_one(image, dir, name.str(), max_pixels, total)); }
        catch (ResourceLimit const&) {throw;}
        catch (std::exception const& error) {
            JSON item = JSON::makeDictionary();
            item.addDictionaryMember("pages", pages_json(image));
            item.addDictionaryMember("object", JSON::makeString(image.id));
            item.addDictionaryMember("reason", JSON::makeString(error.what()));
            skipped.addArrayElement(item);
        }
    }
    JSON result = JSON::makeDictionary();
    result.addDictionaryMember("images", extracted);
    result.addDictionaryMember("skipped_images", skipped);
    return result;
}
} // namespace images
} // namespace

extern "C" int32_t mdspdf_qpdf_extract_images(
    const uint8_t* config, uint64_t length, const char* password,
    uint8_t** result, uint64_t* result_length,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept {
    if (result) *result = nullptr;
    if (result_length) *result_length = 0;
    try {
        return boundary([&] {
            if (!config || !result || !result_length) throw std::invalid_argument("null image argument");
            auto value = JSON::parse(std::string(reinterpret_cast<char const*>(config), length));
#ifdef MDSPDF_TEST_HOOKS
            if (!value.getDictItem("inject_exception").isNull()) throw std::runtime_error("injected image exception");
#endif
            std::string json;
            try {json = images::extract(value, password).unparse();}
            catch (images::ResourceLimit const& e) {
                diagnostic(e.what(), error, capacity, error_length);
                throw;
            }
            auto buffer = static_cast<uint8_t*>(std::malloc(std::max<size_t>(1, json.size())));
            if (!buffer) throw std::bad_alloc();
            std::memcpy(buffer, json.data(), json.size());
            *result = buffer;
            *result_length = json.size();
        }, error, capacity, error_length);
    } catch (...) { return 1; }
}
