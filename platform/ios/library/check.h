// What `lib.rt` exports, as Swift sees it.

#pragma once

#include <stddef.h>
#include <stdint.h>

uint64_t vega_check(const uint8_t *path, size_t length, uint64_t count);
