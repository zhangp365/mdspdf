#pragma once
#include <stdint.h>

// 所有输入均为借用的 UTF-8/字节片段，仅在调用期间有效。
// 诊断写入调用方缓冲区，error_length 为实际写入长度。
// inspect 成功时返回 C++ 分配的 result，长度为 result_length；缓冲区持续有效，
// 直到调用方使用 mdspdf_qpdf_free 释放。失败时 result=nullptr、长度为 0。
extern "C" {
int32_t mdspdf_qpdf_job(const uint8_t* json, uint64_t length,
                      uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
int32_t mdspdf_qpdf_probe(const uint8_t* path, uint64_t length,
                        uint32_t* pages, uint8_t* error,
                        uint64_t capacity, uint64_t* error_length) noexcept;
int32_t mdspdf_qpdf_inspect(const uint8_t* path, uint64_t length,
                          uint8_t** result, uint64_t* result_length,
                          uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
void mdspdf_qpdf_free(uint8_t* buffer) noexcept;
int32_t mdspdf_qpdf_check(const uint8_t* json, uint64_t length, int32_t* exit_code,
                        uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
}
