#define _DEFAULT_SOURCE
#include "qt_native_provider.h"

#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef struct { char mode[128]; } fixture;

static void record(char value) {
    FILE *file = fopen(QT_FIXTURE_LOG, "ab");
    if (file) { fputc(value, file); fclose(file); }
}

static int32_t create(qt_native_byte_span config, void **out) {
    if (!out || (config.len && !config.ptr) || config.len >= 128) return QT_NATIVE_INVALID_REQUEST;
    fixture *instance = calloc(1, sizeof(*instance));
    if (!instance) return QT_NATIVE_INTERNAL_ERROR;
    if (config.len) memcpy(instance->mode, config.ptr, config.len);
    if (strstr(instance->mode, "invalid")) strcpy(instance->mode, "invalid");
    else if (strstr(instance->mode, "duplicate")) strcpy(instance->mode, "duplicate");
    else if (strstr(instance->mode, "cancel")) strcpy(instance->mode, "cancel");
    else strcpy(instance->mode, "ok");
    *out = instance;
    return QT_NATIVE_OK;
}

static void destroy(void *opaque) {
    record('x');
    free(opaque);
}

static int32_t invoke(void *opaque, qt_native_byte_span request,
                      const qt_native_host_call_v1 *host) {
    fixture *instance = opaque;
    static const uint8_t valid[] = "{\"ok\":true}";
    static const uint8_t invalid[] = { 0xff };
    static const uint8_t log_message[] = "fixture callback contract";
    qt_native_byte_span reply;
    (void)request;
    record('i');
    if (!instance || !host || host->abi_version != QT_NATIVE_ABI_V1 ||
        host->struct_size < sizeof(*host) || !host->write_reply || !host->read_blob ||
        !host->is_cancelled || !host->log)
        return QT_NATIVE_INVALID_REQUEST;
    if (host->log(host->context, 0,
                  (qt_native_byte_span){ log_message, sizeof(log_message) - 1 }) != QT_NATIVE_OK)
        return QT_NATIVE_INTERNAL_ERROR;
    size_t written = 1;
    if (host->read_blob(host->context, (qt_native_byte_span){ NULL, 0 }, 0,
                        NULL, 0, &written) != QT_NATIVE_INVALID_REQUEST || written != 0)
        return QT_NATIVE_INTERNAL_ERROR;
    if (!strcmp(instance->mode, "cancel")) {
        for (unsigned int count = 0; count != 500; ++count) {
            if (host->is_cancelled(host->context)) {
                record('c');
                return QT_NATIVE_CANCELLED;
            }
            usleep(1000);
        }
        return QT_NATIVE_INTERNAL_ERROR;
    }
    if (!strcmp(instance->mode, "invalid")) {
        reply = (qt_native_byte_span){ invalid, sizeof(invalid) };
        return host->write_reply(host->context, reply);
    }
    reply = (qt_native_byte_span){ valid, sizeof(valid) - 1 };
    if (host->write_reply(host->context, reply) != QT_NATIVE_OK) return QT_NATIVE_INVALID_REQUEST;
    if (!strcmp(instance->mode, "duplicate")) return host->write_reply(host->context, reply);
    return QT_NATIVE_OK;
}

QT_NATIVE_EXPORT int32_t workspace_provider_get_api(
    uint32_t requested_abi, qt_native_provider_api_v1 *out, uint32_t out_size) {
    if (requested_abi != QT_NATIVE_ABI_V1 || !out || out_size < sizeof(*out)) return QT_NATIVE_BAD_ABI;
    *out = (qt_native_provider_api_v1){ QT_NATIVE_ABI_V1, sizeof(*out), create, invoke, destroy };
    return QT_NATIVE_OK;
}
