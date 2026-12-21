#ifndef ROMMAPPER_TSC16_H
#define ROMMAPPER_TSC16_H

#include "MsxTypes.h"

int romMapperTsc16Create(const char* filename, UInt8* romData,
                         int size, int slot, int sslot, int startPage);

#endif /* ROMMAPPER_TSC16_H */
