#pragma once
#include <stdint.h>

// 所有输入均为借用的 UTF-8/字节片段，仅在调用期间有效。
// 诊断写入调用方缓冲区，error_length 为实际写入长度，无跨边界分配。
extern "C" {
int32_t mdspdf_qpdf_job(const uint8_t* json, uint64_t length,
                      uint8_t* error, uint64_t capacity, uint64_t* error_length) noexcept;
int32_t mdspdf_qpdf_probe(const uint8_t* path, uint64_t length,
                        uint32_t* pages, uint8_t* error,
                        uint64_t capacity, uint64_t* error_length) noexcept;
}
