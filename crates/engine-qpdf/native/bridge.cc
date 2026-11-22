#include "bridge.h"
#include <qpdf/QPDF.hh>
#include <qpdf/QPDFJob.hh>
#include <qpdf/QPDFPageDocumentHelper.hh>
#include <algorithm>
#include <cstring>
#include <stdexcept>
#include <string>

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
        job.initializeFromJson(config);
        job.run();
        if (job.getExitCode() != 0 && job.getExitCode() != 3)
            throw std::runtime_error("QPDFJob failed");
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
