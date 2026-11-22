#include "bridge.h"
#include <qpdf/QPDF.hh>
#include <qpdf/QPDFJob.hh>
#include <qpdf/QPDFPageDocumentHelper.hh>
#include <qpdf/QPDFExc.hh>
#include <qpdf/QPDFLogger.hh>
#include <qpdf/JSON.hh>
#include <algorithm>
#include <cstring>
#include <stdexcept>
#include <string>
#include <filesystem>
#include <map>
#include <set>
#include <cstdlib>

namespace {
void diagnostic(const char* message, uint8_t* output, uint64_t capacity,
                uint64_t* length) noexcept {
    *length = std::min<uint64_t>(std::strlen(message), capacity);
    if (*length) std::memcpy(output, message, static_cast<size_t>(*length));
}

template <typename F>
int32_t boundary(F&& operation, uint8_t* error, uint64_t capacity,
                 uint64_t* length) noexcept {
    *length = 0;
    try {
        operation();
        return 0;
    } catch (QPDFExc const& e) {
        diagnostic(e.what(), error, capacity, length);
        return e.getErrorCode() == qpdf_e_password ? 2 : 3;
    } catch (std::exception const& e) {
        diagnostic(e.what(), error, capacity, length);
    } catch (...) {
        diagnostic("unknown C++ exception", error, capacity, length);
    }
    return 1;
}
}

extern "C" int32_t mdspdf_qpdf_job(
    const uint8_t* json, uint64_t length, uint8_t* error,
    uint64_t capacity, uint64_t* error_length) noexcept {
    return boundary([&] {
        std::string config(reinterpret_cast<const char*>(json), static_cast<size_t>(length));
#ifdef MDSPDF_TEST_HOOKS
        if (config == "test:std-exception") throw std::runtime_error("injected C++ exception");
        if (config == "test:unknown-exception") throw 42;
#endif
        QPDFJob job;
        job.getLogger()->setOutputStreams(&std::cerr, &std::cerr);
        job.initializeFromJson(config);
        job.run();
        if (job.getExitCode() != 0 && job.getExitCode() != 3)
            throw std::runtime_error("QPDFJob failed");
    }, error, capacity, error_length);
}

namespace {
using Object = QPDFObjectHandle;
std::string identity(Object object) {
    return object.isIndirect() ? object.getObjGen().unparse() : object.unparse();
}
JSON text(Object object) {
    return object.isString() ? JSON::makeString(object.getUTF8Value()) : JSON::makeNull();
}
JSON affected_bytes(Object value, uint64_t size) {
    auto ranges = value.getKeyIfDict("/ByteRange");
    if (!ranges.isArray() || ranges.getArrayNItems() < 4 || ranges.getArrayNItems() % 2) return JSON::makeNull();
    uint64_t sum = 0, last = 0;
    for (int i = 0; i < ranges.getArrayNItems(); i += 2) {
        auto offset = ranges.getArrayItem(i), length = ranges.getArrayItem(i + 1);
        if (!offset.isInteger() || !length.isInteger() || offset.getIntValue() < 0 || length.getIntValue() < 0) return JSON::makeNull();
        uint64_t start = offset.getUIntValue(), count = length.getUIntValue();
        if (start < last || start > size || count > size - start) return JSON::makeNull();
        last = start + count;
        sum += count;
    }
    return JSON::makeNumber(std::to_string(sum));
}
JSON inspect_pdf(std::string const& filename) {
    QPDF pdf;
    pdf.setSuppressWarnings(true);
    pdf.processFile(filename.c_str());
    auto pages = QPDFPageDocumentHelper(pdf).getAllPages();
    auto size = std::filesystem::file_size(std::filesystem::path(std::u8string(filename.begin(), filename.end())));
    auto invalid = [&](char const* message) { throw QPDFExc(qpdf_e_damaged_pdf, filename, "signature preflight", 0, message); };
    JSON result = JSON::makeDictionary();
    result.addDictionaryMember("pages", JSON::makeInt(pages.size()));
    result.addDictionaryMember("encrypted", JSON::makeBool(pdf.isEncrypted()));
    result.addDictionaryMember("pdf_version", JSON::makeString(pdf.getPDFVersion()));
    JSON metadata = JSON::makeDictionary();
    auto info = pdf.getTrailer().getKeyIfDict("/Info");
    for (auto const& key: {"Title", "Author", "Subject", "Keywords", "Creator", "Producer", "CreationDate", "ModDate"}) {
        metadata.addDictionaryMember(key, text(info.getKeyIfDict(std::string("/") + key)));
    }
    result.addDictionaryMember("metadata", metadata);
    // 页面上的 Widget 可以是字段的子对象；沿 Parent 将首个页面关联到字段。
    std::map<std::string, int> field_pages;
    for (size_t p = 0; p < pages.size(); ++p) {
        auto annotations = pages[p].getObjectHandle().getKeyIfDict("/Annots");
        if (!annotations.isArray()) continue;
        for (int a = 0; a < annotations.getArrayNItems(); ++a) {
            auto node = annotations.getArrayItem(a);
            std::set<std::string> seen;
            while (node.isDictionary()) {
                auto id = identity(node);
                if (seen.size() > 128 || !seen.insert(id).second) invalid("cyclic or excessive signature Parent");
                field_pages.emplace(id, static_cast<int>(p + 1));
                node = node.getKeyIfDict("/Parent");
            }
        }
    }
    JSON signatures = JSON::makeArray();
    std::set<std::string> values;
    auto append = [&](Object value, std::string const& name, Object field) {
        if (value.isNull() || !values.insert(identity(value)).second) return;
        JSON signature = JSON::makeDictionary();
        auto page = field.isNull() ? field_pages.end() : field_pages.find(identity(field));
        signature.addDictionaryMember("page", page == field_pages.end() ? JSON::makeNull() : JSON::makeInt(page->second));
        signature.addDictionaryMember("field", name.empty() ? JSON::makeNull() : JSON::makeString(name));
        auto filter = value.getKeyIfDict("/SubFilter");
        signature.addDictionaryMember("subfilter", filter.isName() ? JSON::makeString(filter.getName().substr(1)) : JSON::makeNull());
        signature.addDictionaryMember("bytes_affected", affected_bytes(value, size));
        signatures.addArrayElement(signature);
    };
    std::set<std::string> visited;
    auto walk = [&](auto&& self, Object field, std::string name, Object type, unsigned depth) -> void {
        if (!field.isDictionary()) invalid("invalid AcroForm field");
        if (depth > 128 || !visited.insert(identity(field)).second) invalid("cyclic or excessive AcroForm fields");
        auto local_name = field.getKeyIfDict("/T");
        if (local_name.isString()) {
            if (!name.empty()) name += ".";
            name += local_name.getUTF8Value();
        }
        auto local_type = field.getKeyIfDict("/FT");
        if (!local_type.isNull() && !local_type.isName()) invalid("invalid AcroForm field type");
        if (!local_type.isNull()) type = local_type;
        if (type.isNameAndEquals("/Sig")) append(field.getKeyIfDict("/V"), name, field);
        auto kids = field.getKeyIfDict("/Kids");
        if (!kids.isNull() && !kids.isArray()) invalid("invalid AcroForm Kids");
        if (kids.isArray()) for (int i = 0; i < kids.getArrayNItems(); ++i) self(self, kids.getArrayItem(i), name, type, depth + 1);
    };
    auto form = pdf.getRoot().getKeyIfDict("/AcroForm");
    if (!form.isNull() && !form.isDictionary()) invalid("invalid AcroForm");
    auto fields = form.getKeyIfDict("/Fields");
    if (!fields.isNull() && !fields.isArray()) invalid("invalid AcroForm Fields");
    if (fields.isArray()) for (int i = 0; i < fields.getArrayNItems(); ++i) walk(walk, fields.getArrayItem(i), "", Object::newNull(), 0);
    auto perms = pdf.getRoot().getKeyIfDict("/Perms");
    if (!perms.isNull() && !perms.isDictionary()) invalid("invalid document Perms");
    if (perms.isDictionary()) for (auto const& key: perms.getKeys()) append(perms.getKey(key), "", Object::newNull());
    result.addDictionaryMember("signatures", signatures);
    JSON warnings = JSON::makeArray();
    for (auto const& warning: pdf.getWarnings()) warnings.addArrayElement(JSON::makeString(warning.what()));
    result.addDictionaryMember("qpdf_warnings", warnings);
    return result;
}
}

extern "C" int32_t mdspdf_qpdf_inspect(
    const uint8_t* path, uint64_t length, uint8_t** result, uint64_t* result_length,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept {
    *result = nullptr;
    *result_length = 0;
    return boundary([&] {
        auto json = inspect_pdf(std::string(reinterpret_cast<const char*>(path), length)).unparse();
        auto buffer = static_cast<uint8_t*>(std::malloc(json.size()));
        if (!buffer) throw std::bad_alloc();
        std::memcpy(buffer, json.data(), json.size());
        *result = buffer;
        *result_length = json.size();
    }, error, capacity, error_length);
}
extern "C" void mdspdf_qpdf_free(uint8_t* buffer) noexcept { std::free(buffer); }

extern "C" int32_t mdspdf_qpdf_check(
    const uint8_t* json, uint64_t length, int32_t* exit_code,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept {
    return boundary([&] {
        QPDFJob job;
        try {
            job.initializeFromJson(std::string(reinterpret_cast<const char*>(json), length));
            job.run();
            *exit_code = job.getExitCode();
        } catch (std::exception const& e) {
            // qpdf CLI 同样将 QPDFJob 的正常解析/执行异常映射为 2。
            std::cerr << "qpdf: " << e.what() << '\n';
            *exit_code = QPDFJob::EXIT_ERROR;
        }
        std::cout.flush();
        std::cerr.flush();
    }, error, capacity, error_length);
}

extern "C" int32_t mdspdf_qpdf_probe(
    const uint8_t* path, uint64_t length, uint32_t* pages,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept {
    return boundary([&] {
        std::string filename(reinterpret_cast<const char*>(path), static_cast<size_t>(length));
        QPDF pdf;
        pdf.processFile(filename.c_str());
        *pages = static_cast<uint32_t>(QPDFPageDocumentHelper(pdf).getAllPages().size());
    }, error, capacity, error_length);
}
