#include <qpdf/QPDFObjectHandle.hh>

namespace {
namespace watermarks {

bool has_watermark_piece_info(Object dict) {
    auto piece = dict.getKeyIfDict("/PieceInfo");
    if (!piece.isDictionary()) return false;
    for (auto const& key : piece.getKeys()) {
        auto app = piece.getKeyIfDict(key);
        if (!app.isDictionary()) continue;
        auto priv = app.getKey("/Private");
        if (priv.isNameAndEquals("/Watermark")) return true;
        if (priv.isDictionary()) {
            auto sub = priv.getKey("/Subtype");
            if (sub.isNameAndEquals("/Watermark")) return true;
        }
    }
    return false;
}

bool is_watermark_ocg(Object oc) {
    if (!oc.isDictionary()) return false;
    auto usage = oc.getKeyIfDict("/Usage");
    if (!usage.isDictionary()) return false;
    auto elem = usage.getKeyIfDict("/PageElement");
    if (!elem.isDictionary()) return false;
    return elem.getKey("/Subtype").isNameAndEquals("/Watermark");
}

bool is_watermark_form(Object obj) {
    if (!obj.isStream()) return false;
    auto dict = obj.getDict();
    if (!dict.getKey("/Subtype").isNameAndEquals("/Form")) return false;
    if (has_watermark_piece_info(dict)) return true;
    auto oc = dict.getKey("/OC");
    if (is_watermark_ocg(oc)) return true;
    auto oc_type = oc.isDictionary() ? oc.getKey("/Type") : Object::newNull();
    if (oc_type.isNameAndEquals("/OCMD")) {
        auto ocgs = oc.getKey("/OCGs");
        if (is_watermark_ocg(ocgs)) return true;
        if (ocgs.isArray() && ocgs.getArrayNItems() > 0) {
            bool all_wm = true;
            for (int i = 0; i < ocgs.getArrayNItems(); ++i) {
                if (!is_watermark_ocg(ocgs.getArrayItem(i))) {
                    all_wm = false;
                    break;
                }
            }
            if (all_wm) return true;
        }
    }
    return false;
}

void strip_xobjects_recursive(Object resources, std::set<std::string>& visited, bool& stripped, unsigned depth) {
    if (depth > 32 || !resources.isDictionary()) return;
    auto xobjs = resources.getKeyIfDict("/XObject");
    if (!xobjs.isDictionary()) return;
    for (auto const& name : xobjs.getKeys()) {
        auto obj = xobjs.getKey(name);
        if (!obj.isStream()) continue;
        if (obj.isIndirect()) {
            auto id = obj.getObjGen().unparse();
            if (!visited.insert(id).second) continue;
        }
        if (is_watermark_form(obj)) {
            obj.replaceStreamData("", Object::newNull(), Object::newNull());
            stripped = true;
            continue;
        }
        auto dict = obj.getDict();
        if (dict.getKey("/Subtype").isNameAndEquals("/Form")) {
            strip_xobjects_recursive(dict.getKeyIfDict("/Resources"), visited, stripped, depth + 1);
        }
    }
}

void strip_watermark_annots(Object page_dict, bool& stripped) {
    auto annots = page_dict.getKey("/Annots");
    if (!annots.isArray()) return;
    auto count = annots.getArrayNItems();
    bool page_changed = false;
    auto kept = Object::newArray();
    for (int i = 0; i < count; ++i) {
        auto annot = annots.getArrayItem(i);
        if (annot.isDictionary() && annot.getKey("/Subtype").isNameAndEquals("/Watermark")) {
            page_changed = true;
            stripped = true;
        } else {
            kept.appendItem(annot);
        }
    }
    if (!page_changed) return;
    if (kept.getArrayNItems() == 0) {
        page_dict.removeKey("/Annots");
    } else {
        page_dict.replaceKey("/Annots", kept);
    }
}

void disable_watermark_ocgs(QPDF& pdf, bool& stripped) {
    auto oc_props = pdf.getRoot().getKeyIfDict("/OCProperties");
    if (!oc_props.isDictionary()) return;
    auto ocgs = oc_props.getKey("/OCGs");
    if (!ocgs.isArray()) return;
    std::set<std::string> wm_ids;
    std::vector<Object> wm_objs;
    for (int i = 0; i < ocgs.getArrayNItems(); ++i) {
        auto ocg = ocgs.getArrayItem(i);
        if (ocg.isIndirect() && is_watermark_ocg(ocg)) {
            auto id = ocg.getObjGen().unparse();
            if (wm_ids.insert(id).second) wm_objs.push_back(ocg);
        }
    }
    if (wm_objs.empty()) return;
    auto def = oc_props.getKeyIfDict("/D");
    if (!def.isDictionary()) return;
    auto on = def.getKey("/ON");
    if (on.isArray()) {
        auto kept_on = Object::newArray();
        bool changed = false;
        for (int i = 0; i < on.getArrayNItems(); ++i) {
            auto item = on.getArrayItem(i);
            if (item.isIndirect() && wm_ids.count(item.getObjGen().unparse())) {
                changed = true;
                stripped = true;
            } else {
                kept_on.appendItem(item);
            }
        }
        if (changed) def.replaceKey("/ON", kept_on);
    }
    auto off = def.getKey("/OFF");
    std::set<std::string> already_off;
    auto next_off = Object::newArray();
    if (off.isArray()) {
        for (int i = 0; i < off.getArrayNItems(); ++i) {
            auto item = off.getArrayItem(i);
            if (item.isIndirect()) already_off.insert(item.getObjGen().unparse());
            next_off.appendItem(item);
        }
    }
    bool added_off = false;
    for (auto const& obj : wm_objs) {
        if (!already_off.count(obj.getObjGen().unparse())) {
            next_off.appendItem(obj);
            added_off = true;
            stripped = true;
        }
    }
    if (added_off) def.replaceKey("/OFF", next_off);
}

class WatermarkArtifactFilter final : public QPDFObjectHandle::TokenFilter {
    std::vector<QPDFTokenizer::Token> pending;
    int skip_depth = 0;
    bool& stripped;

    bool is_watermark_bdc() const {
        bool has_artifact = false;
        bool has_watermark = false;
        for (auto const& tok : pending) {
            if (tok.getType() == QPDFTokenizer::tt_name) {
                if (tok.getValue() == "/Artifact") has_artifact = true;
                if (tok.getValue() == "/Watermark") has_watermark = true;
            }
        }
        return has_artifact && has_watermark;
    }

    void flush_pending() {
        for (auto const& tok : pending) writeToken(tok);
        pending.clear();
    }

  public:
    explicit WatermarkArtifactFilter(bool& flag) : stripped(flag) {}

    void handleToken(QPDFTokenizer::Token const& token) override {
        if (token.getType() == QPDFTokenizer::tt_word) {
            auto const& op = token.getValue();
            if (skip_depth > 0) {
                if (op == "BMC" || op == "BDC") {
                    ++skip_depth;
                } else if (op == "EMC") {
                    --skip_depth;
                }
                pending.clear();
                return;
            }
            if (op == "BDC" && is_watermark_bdc()) {
                skip_depth = 1;
                stripped = true;
                pending.clear();
                return;
            }
            flush_pending();
            writeToken(token);
            return;
        }
        if (skip_depth == 0) pending.push_back(token);
    }

    void handleEOF() override {
        if (skip_depth == 0) flush_pending();
        pending.clear();
    }
};

bool stream_mentions_watermark(QPDFPageObjectHelper& page) {
    for (auto& stream : page.getPageContents()) {
        if (!stream.isStream()) continue;
        try {
            auto buf = stream.getStreamData();
            std::string_view view(reinterpret_cast<char const*>(buf->getBuffer()), buf->getSize());
            if (view.find("/Watermark") != std::string_view::npos &&
                view.find("/Artifact") != std::string_view::npos) {
                return true;
            }
        } catch (...) {
        }
    }
    return false;
}

bool strip_structural_watermarks(QPDF& pdf) {
    bool stripped = false;
    std::set<std::string> visited_xobjs;
    disable_watermark_ocgs(pdf, stripped);
    auto pages = QPDFPageDocumentHelper(pdf).getAllPages();
    for (auto& page : pages) {
        auto page_dict = page.getObjectHandle();
        strip_xobjects_recursive(page_dict.getKeyIfDict("/Resources"), visited_xobjs, stripped, 0);
        strip_watermark_annots(page_dict, stripped);
        if (stream_mentions_watermark(page)) {
            bool stream_stripped = false;
            WatermarkArtifactFilter filter(stream_stripped);
            page.filterPageContents(&filter);
            if (stream_stripped) stripped = true;
        }
    }
    return stripped;
}

}
}

extern "C" int32_t mdspdf_qpdf_strip_watermarks_memory(
    const uint8_t* path, uint64_t length, const char* password,
    uint8_t** result, uint64_t* result_length, uint8_t* stripped_out,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept {
    if (result) *result = nullptr;
    if (result_length) *result_length = 0;
    if (stripped_out) *stripped_out = 0;
    return boundary([&] {
        if (!path || !result || !result_length || !stripped_out) {
            throw std::invalid_argument("null strip_watermarks argument");
        }
        std::string filename(reinterpret_cast<const char*>(path), static_cast<size_t>(length));
        QPDF pdf;
        pdf.setSuppressWarnings(true);
        pdf.processFile(filename.c_str(), password);
        bool stripped = watermarks::strip_structural_watermarks(pdf);
        if (!stripped) {
            *stripped_out = 0;
            return;
        }
        QPDFWriter writer(pdf);
        writer.setOutputMemory();
        writer.setPreserveEncryption(false);
        writer.write();
        auto bytes = writer.getBufferSharedPointer();
        if (bytes->getSize() > 1024ULL * 1024 * 1024) {
            throw std::runtime_error("stripped PDF exceeds 1 GiB");
        }
        auto buffer = static_cast<uint8_t*>(std::malloc(std::max<size_t>(1, bytes->getSize())));
        if (!buffer) throw std::bad_alloc();
        std::memcpy(buffer, bytes->getBuffer(), bytes->getSize());
        *result = buffer;
        *result_length = bytes->getSize();
        *stripped_out = 1;
    }, error, capacity, error_length);
}
