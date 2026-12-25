#pragma once
#include <stdint.h>

extern "C" {
int32_t mdspdf_qpdf_job(const uint8_t* json, uint64_t length,
                        uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
int32_t mdspdf_qpdf_probe(const uint8_t* path, uint64_t length,
                          uint32_t* pages, uint8_t* error,
                          uint64_t capacity, uint64_t* error_length) noexcept;
int32_t mdspdf_qpdf_inspect(const uint8_t* path, uint64_t length,
                            const char* password, uint8_t strict_signatures,
                            uint8_t** result, uint64_t* result_length,
                            uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
int32_t mdspdf_qpdf_decrypt_memory(const uint8_t* path, uint64_t length, const char* password,
    uint8_t** result, uint64_t* result_length,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
int32_t mdspdf_qpdf_strip_watermarks_memory(const uint8_t* path, uint64_t length, const char* password,
    uint8_t** result, uint64_t* result_length, uint8_t* stripped_out,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
int32_t mdspdf_qpdf_extract_images(const uint8_t* config, uint64_t length, const char* password,
    uint8_t** result, uint64_t* result_length,
    uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
void mdspdf_qpdf_free(uint8_t* buffer) noexcept;
int32_t mdspdf_qpdf_check(const uint8_t* json, uint64_t length, int32_t* exit_code,
                          uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
}
