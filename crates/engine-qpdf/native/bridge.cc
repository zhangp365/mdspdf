#include "bridge.h"
#include <qpdf/QPDFWriter.hh>
#include <sstream>
#include <qpdf/QPDF.hh>
#include <qpdf/QPDFJob.hh>
#include <qpdf/QPDFPageDocumentHelper.hh>
#include <qpdf/QPDFExc.hh>
#include <qpdf/QPDFLogger.hh>
#include <qpdf/JSON.hh>
#include <algorithm>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <iostream>
#include <map>
#include <set>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
using Object = QPDFObjectHandle;

void diagnostic(const char* message, uint8_t* output, uint64_t capacity,
                uint64_t* length) noexcept {
    if (!length) return;
    if (!output || capacity == 0 || !message) {
        *length = 0;
        return;
    }
    *length = std::min<uint64_t>(std::strlen(message), capacity);
    if (*length) std::memcpy(output, message, static_cast<size_t>(*length));
}

template <typename F>
int32_t boundary(F&& operation, uint8_t* error, uint64_t capacity,
                 uint64_t* length) noexcept {
    if (length) *length = 0;
    try {
        operation();
        return 0;
    } catch (QPDFExc const& e) {
        diagnostic(e.what(), error, capacity, length);
        auto code = e.getErrorCode();
        if (code == qpdf_e_password) return 2;
        if (code == qpdf_e_system || code == qpdf_e_internal) return 4;
        return 3;
    } catch (std::exception const& e) {
        diagnostic(e.what(), error, capacity, length);
        if (std::string(e.what()).find("quota exceeded") != std::string::npos) return 6;
    } catch (...) {
        diagnostic("unknown C++ exception", error, capacity, length);
    }
    return 1;
}

std::string value_identity(Object object, std::string const& name) {
    if (object.isIndirect()) return "I:" + object.getObjGen().unparse();
    return "D:" + name + ":" + object.unparse();
}

JSON text_or_null(Object object) {
    return object.isString() ? JSON::makeString(object.getUTF8Value()) : JSON::makeNull();
}

JSON affected_bytes(Object value, uint64_t size) {
    auto ranges = value.getKeyIfDict("/ByteRange");
    if (!ranges.isArray() || ranges.getArrayNItems() < 4 || ranges.getArrayNItems() % 2) {
        return JSON::makeNull();
    }
    uint64_t sum = 0;
    uint64_t last = 0;
    for (int i = 0; i < ranges.getArrayNItems(); i += 2) {
        auto offset = ranges.getArrayItem(i);
        auto length = ranges.getArrayItem(i + 1);
        if (!offset.isInteger() || !length.isInteger() ||
            offset.getIntValue() < 0 || length.getIntValue() < 0) {
            return JSON::makeNull();
        }
        uint64_t start = offset.getUIntValue();
        uint64_t count = length.getUIntValue();
        if (start < last || start > size || count > size - start) return JSON::makeNull();
        last = start + count;
        sum += count;
    }
    return JSON::makeNumber(std::to_string(sum));
}

std::map<std::string, int> collect_field_pages(
    std::vector<QPDFPageObjectHelper> const& pages,
    std::string const& filename) {
    auto invalid = [&](char const* msg) {
        throw QPDFExc(qpdf_e_damaged_pdf, filename, "signature preflight", 0, msg);
    };
    std::map<std::string, int> field_pages;
    for (size_t p = 0; p < pages.size(); ++p) {
        auto annotations = pages[p].getObjectHandle().getKeyIfDict("/Annots");
        if (!annotations.isArray()) continue;
        for (int a = 0; a < annotations.getArrayNItems(); ++a) {
            auto node = annotations.getArrayItem(a);
            std::set<std::string> seen;
            unsigned hops = 0;
            while (node.isDictionary()) {
                if (++hops > 128) invalid("excessive signature Parent depth");
                if (node.isIndirect()) {
                    auto id = node.getObjGen().unparse();
                    if (!seen.insert(id).second) invalid("cyclic signature Parent");
                    field_pages.emplace(id, static_cast<int>(p + 1));
                }
                node = node.getKeyIfDict("/Parent");
            }
        }
    }
    return field_pages;
}

JSON collect_signatures(
    QPDF& pdf,
    std::vector<QPDFPageObjectHelper> const& pages,
    uint64_t file_size,
    std::string const& filename) {
    auto invalid = [&](char const* msg) {
        throw QPDFExc(qpdf_e_damaged_pdf, filename, "signature preflight", 0, msg);
    };
    auto field_pages = collect_field_pages(pages, filename);
    JSON signatures = JSON::makeArray();
    std::set<std::string> seen_values;
    auto append = [&](Object value, std::string const& name, Object field) {
        if (value.isNull()) return;
        if (!value.isDictionary()) invalid("invalid signature value");
        if (!seen_values.insert(value_identity(value, name)).second) return;
        JSON signature = JSON::makeDictionary();
        auto page = field.isIndirect() ? field_pages.find(field.getObjGen().unparse()) : field_pages.end();
        signature.addDictionaryMember("page", page == field_pages.end() ? JSON::makeNull() : JSON::makeInt(page->second));
        signature.addDictionaryMember("field", name.empty() ? JSON::makeNull() : JSON::makeString(name));
        auto filter = value.getKeyIfDict("/SubFilter");
        signature.addDictionaryMember("subfilter", filter.isName() ? JSON::makeString(filter.getName().substr(1)) : JSON::makeNull());
        signature.addDictionaryMember("bytes_affected", affected_bytes(value, file_size));
        signatures.addArrayElement(signature);
    };
    std::set<std::string> ancestors;
    size_t visited_nodes = 0;
    auto walk = [&](auto&& self, Object field, std::string name, Object type, unsigned depth) -> void {
        if (!field.isDictionary()) invalid("invalid AcroForm field");
        if (depth > 128 || ++visited_nodes > 100000) invalid("excessive AcroForm fields");
        std::string indirect_id;
        if (field.isIndirect()) {
            indirect_id = field.getObjGen().unparse();
            if (!ancestors.insert(indirect_id).second) invalid("cyclic AcroForm fields");
        }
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
        if (kids.isArray()) {
            for (int i = 0; i < kids.getArrayNItems(); ++i) {
                self(self, kids.getArrayItem(i), name, type, depth + 1);
            }
        }
        if (!indirect_id.empty()) ancestors.erase(indirect_id);
    };
    auto form = pdf.getRoot().getKeyIfDict("/AcroForm");
    if (!form.isNull() && !form.isDictionary()) invalid("invalid AcroForm");
    auto fields = form.getKeyIfDict("/Fields");
    if (!fields.isNull() && !fields.isArray()) invalid("invalid AcroForm Fields");
    if (fields.isArray()) {
        for (int i = 0; i < fields.getArrayNItems(); ++i) {
            walk(walk, fields.getArrayItem(i), "", Object::newNull(), 0);
        }
    }
    auto perms = pdf.getRoot().getKeyIfDict("/Perms");
    if (!perms.isNull() && !perms.isDictionary()) invalid("invalid document Perms");
    if (perms.isDictionary()) {
        for (auto const& key : perms.getKeys()) {
            append(perms.getKey(key), "", Object::newNull());
        }
    }
    return signatures;
}

JSON build_metadata(QPDF& pdf) {
    JSON metadata = JSON::makeDictionary();
    auto info = pdf.getTrailer().getKeyIfDict("/Info");
    for (auto const& key : {"Title", "Author", "Subject", "Keywords", "Creator", "Producer", "CreationDate", "ModDate"}) {
        metadata.addDictionaryMember(key, text_or_null(info.getKeyIfDict(std::string("/") + key)));
    }
    return metadata;
}

JSON inspect_pdf(std::string const& filename, bool strict_signatures, char const* password) {
    QPDF pdf;
    pdf.setSuppressWarnings(true);
    pdf.processFile(filename.c_str(), password);
    auto pages = QPDFPageDocumentHelper(pdf).getAllPages();
    auto size = std::filesystem::file_size(
        std::filesystem::path(std::u8string(filename.begin(), filename.end())));
    JSON result = JSON::makeDictionary();
    result.addDictionaryMember("pages", JSON::makeInt(pages.size()));
    result.addDictionaryMember("encrypted", JSON::makeBool(pdf.isEncrypted()));
    result.addDictionaryMember("pdf_version", JSON::makeString(pdf.getPDFVersion()));
    result.addDictionaryMember("metadata", build_metadata(pdf));
    if (strict_signatures) {
        result.addDictionaryMember("signatures", collect_signatures(pdf, pages, size, filename));
        result.addDictionaryMember("signature_warning", JSON::makeNull());
    } else {
        try {
            result.addDictionaryMember("signatures", collect_signatures(pdf, pages, size, filename));
            result.addDictionaryMember("signature_warning", JSON::makeNull());
        } catch (QPDFExc const& e) {
            result.addDictionaryMember("signatures", JSON::makeNull());
            result.addDictionaryMember("signature_warning", JSON::makeString(e.what()));
        }
    }
    JSON warnings = JSON::makeArray();
    for (auto const& warning : pdf.getWarnings()) {
        warnings.addArrayElement(JSON::makeString(warning.what()));
    }
    result.addDictionaryMember("qpdf_warnings", warnings);
    return result;
}
}

extern "C" int32_t mdspdf_qpdf_job(
    const uint8_t* json, uint64_t length, uint8_t* error,
    uint64_t capacity, uint64_t* error_length) noexcept {
    return boundary([&] {
        if (!json && length > 0) throw std::invalid_argument("null json buffer");
        std::string config(reinterpret_cast<const char*>(json), static_cast<size_t>(length));
#ifdef MDSPDF_TEST_HOOKS
        if (config == "test:std-exception") throw std::runtime_error("injected C++ exception");
        if (config == "test:unknown-exception") throw 42;
#endif
        QPDFJob job;
        std::ostringstream diagnostics;
        job.getLogger()->setOutputStreams(&diagnostics, &diagnostics);
        job.initializeFromJson(config);
        job.run();
        if (job.getExitCode() != 0 && job.getExitCode() != 3) {
            throw std::runtime_error("QPDFJob failed");
        }
    }, error, capacity, error_length);
}

extern "C" int32_t mdspdf_qpdf_inspect(
    const uint8_t* path, uint64_t length, const char* password, uint8_t strict_signatures,
    uint8_t** result, uint64_t* result_length,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept {
    if (result) *result = nullptr;
    if (result_length) *result_length = 0;
    return boundary([&] {
        if (!path || !result || !result_length) throw std::invalid_argument("null inspect argument");
        auto json = inspect_pdf(
            std::string(reinterpret_cast<const char*>(path), static_cast<size_t>(length)),
            strict_signatures != 0, password).unparse();
        auto alloc_size = std::max<size_t>(json.size(), 1);
        auto buffer = static_cast<uint8_t*>(std::malloc(alloc_size));
        if (!buffer) throw std::bad_alloc();
        if (!json.empty()) std::memcpy(buffer, json.data(), json.size());
        *result = buffer;
        *result_length = json.size();
    }, error, capacity, error_length);
}

extern "C" void mdspdf_qpdf_free(uint8_t* buffer) noexcept {
    std::free(buffer);
}

extern "C" int32_t mdspdf_qpdf_check(
    const uint8_t* json, uint64_t length, int32_t* exit_code,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept {
    return boundary([&] {
        if (!json || !exit_code) throw std::invalid_argument("null check argument");
        QPDFJob job;
        try {
            job.initializeFromJson(
                std::string(reinterpret_cast<const char*>(json), static_cast<size_t>(length)));
            job.run();
            *exit_code = job.getExitCode();
        } catch (std::exception const& e) {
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
        if (!path || !pages) throw std::invalid_argument("null probe argument");
        std::string filename(reinterpret_cast<const char*>(path), static_cast<size_t>(length));
        QPDF pdf;
        pdf.setSuppressWarnings(true);
        pdf.processFile(filename.c_str());
        *pages = static_cast<uint32_t>(QPDFPageDocumentHelper(pdf).getAllPages().size());
    }, error, capacity, error_length);
}

extern "C" int32_t mdspdf_qpdf_decrypt_memory(
    const uint8_t* path, uint64_t length, const char* password,
    uint8_t** result, uint64_t* result_length,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept {
    if (result) *result = nullptr;
    if (result_length) *result_length = 0;
    return boundary([&] {
        if (!path || !result || !result_length) throw std::invalid_argument("null decrypt argument");
        std::string filename(reinterpret_cast<const char*>(path), static_cast<size_t>(length));
        QPDF pdf;
        pdf.setSuppressWarnings(true);
        pdf.processFile(filename.c_str(), password);
        QPDFWriter writer(pdf);
        writer.setOutputMemory();
        writer.setPreserveEncryption(false);
        writer.write();
        auto bytes = writer.getBufferSharedPointer();
        if (bytes->getSize() > 1024ULL * 1024 * 1024) throw std::runtime_error("decrypted PDF exceeds 1 GiB");
        auto buffer = static_cast<uint8_t*>(std::malloc(std::max<size_t>(1, bytes->getSize())));
        if (!buffer) throw std::bad_alloc();
        std::memcpy(buffer, bytes->getBuffer(), bytes->getSize());
        *result = buffer;
        *result_length = bytes->getSize();
    }, error, capacity, error_length);
}

#include "images.hh"
#include "watermarks.hh"
