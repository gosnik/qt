#include "qt_native_provider.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct { int unused; } provider;

#ifndef QT_PROVIDER_INVALID_ABI
static int32_t create(qt_native_byte_span config, void **out) {
    if (!out || (config.len && !config.ptr)) return QT_NATIVE_INVALID_REQUEST;
    *out = NULL;
    provider *p = calloc(1, sizeof(*p));
    if (!p) return QT_NATIVE_INTERNAL_ERROR;
    *out = p;
    return QT_NATIVE_OK;
}

static void destroy(void *instance) { free(instance); }

static int32_t invoke(void *instance, qt_native_byte_span request,
                      const qt_native_host_call_v1 *host) {
    if (!instance || !host || !host->write_reply || !host->is_cancelled ||
        !request.ptr || request.len == 0 || request.len > 4096) return QT_NATIVE_INVALID_REQUEST;
    if (host->is_cancelled(host->context)) return QT_NATIVE_CANCELLED;
#ifdef QT_PROVIDER_TEST_INTERRUPTION
    _Exit(77);
#endif
    char input[4097];
    memcpy(input, request.ptr, request.len);
    input[request.len] = '\0';
    double a, b, theta1, theta2;
    int consumed = 0;
    /* This deliberately accepts exactly the documented compact fixture DTO. */
    if (sscanf(input, "{\"lengths\":[%lf,%lf],\"angles\":[%lf,%lf]}%n",
               &a, &b, &theta1, &theta2, &consumed) != 4 || consumed != (int)request.len ||
        !isfinite(a) || !isfinite(b) || a <= 0 || b <= 0 || !isfinite(theta1) ||
        !isfinite(theta2)) return QT_NATIVE_INVALID_REQUEST;
    double x = a * cos(theta1) + b * cos(theta1 + theta2);
    double y = a * sin(theta1) + b * sin(theta1 + theta2);
    if (!isfinite(x) || !isfinite(y)) return QT_NATIVE_INVALID_REQUEST;
    char output[160];
    int count = snprintf(output, sizeof(output), "{\"x\":%.17g,\"y\":%.17g}", x, y);
    if (count < 0 || (size_t)count >= sizeof(output)) return QT_NATIVE_INTERNAL_ERROR;
    qt_native_byte_span reply = { (const uint8_t *)output, (size_t)count };
    return host->write_reply(host->context, reply);
}
#endif

QT_NATIVE_EXPORT int32_t workspace_provider_get_api(
    uint32_t requested_abi, qt_native_provider_api_v1 *out, uint32_t out_size) {
#ifdef QT_PROVIDER_INVALID_ABI
    (void)requested_abi; (void)out; (void)out_size;
    return QT_NATIVE_BAD_ABI;
#else
    if (requested_abi != QT_NATIVE_ABI_V1 || !out || out_size < sizeof(*out)) return QT_NATIVE_BAD_ABI;
    qt_native_provider_api_v1 api = {
        QT_NATIVE_ABI_V1, (uint32_t)sizeof(api), create, invoke, destroy
    };
    *out = api;
    return QT_NATIVE_OK;
#endif
}
