#include "qt_native_provider.h"

#include <stddef.h>
#include <stdio.h>

#define VALUE(name, value) printf(name "=%zu\n", (size_t)(value))

int main(void) {
    VALUE("byte_span.size", sizeof(qt_native_byte_span));
    VALUE("byte_span.align", _Alignof(qt_native_byte_span));
    VALUE("byte_span.ptr", offsetof(qt_native_byte_span, ptr));
    VALUE("byte_span.len", offsetof(qt_native_byte_span, len));
    VALUE("host.size", sizeof(qt_native_host_call_v1));
    VALUE("host.align", _Alignof(qt_native_host_call_v1));
    VALUE("host.abi_version", offsetof(qt_native_host_call_v1, abi_version));
    VALUE("host.struct_size", offsetof(qt_native_host_call_v1, struct_size));
    VALUE("host.context", offsetof(qt_native_host_call_v1, context));
    VALUE("host.write_reply", offsetof(qt_native_host_call_v1, write_reply));
    VALUE("host.read_blob", offsetof(qt_native_host_call_v1, read_blob));
    VALUE("host.is_cancelled", offsetof(qt_native_host_call_v1, is_cancelled));
    VALUE("host.log", offsetof(qt_native_host_call_v1, log));
    VALUE("provider.size", sizeof(qt_native_provider_api_v1));
    VALUE("provider.align", _Alignof(qt_native_provider_api_v1));
    VALUE("provider.abi_version", offsetof(qt_native_provider_api_v1, abi_version));
    VALUE("provider.struct_size", offsetof(qt_native_provider_api_v1, struct_size));
    VALUE("provider.create", offsetof(qt_native_provider_api_v1, create));
    VALUE("provider.invoke", offsetof(qt_native_provider_api_v1, invoke));
    VALUE("provider.destroy", offsetof(qt_native_provider_api_v1, destroy));
    VALUE("status.ok", QT_NATIVE_OK);
    VALUE("status.bad_abi", QT_NATIVE_BAD_ABI);
    VALUE("status.invalid_request", QT_NATIVE_INVALID_REQUEST);
    VALUE("status.cancelled", QT_NATIVE_CANCELLED);
    VALUE("status.internal_error", QT_NATIVE_INTERNAL_ERROR);
    return 0;
}
