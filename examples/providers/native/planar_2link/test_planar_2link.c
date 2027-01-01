#include "qt_native_provider.h"
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

static char reply[256]; static size_t reply_len; static int replies;
static int32_t write_reply(void *ctx, qt_native_byte_span bytes) {
    (void)ctx; assert(++replies == 1); assert(bytes.len < sizeof(reply));
    memcpy(reply, bytes.ptr, bytes.len); reply_len = bytes.len; return QT_NATIVE_OK;
}
static uint8_t not_cancelled(void *ctx) { (void)ctx; return 0; }
int main(void) {
    qt_native_provider_api_v1 api = {0};
    assert(workspace_provider_get_api(QT_NATIVE_ABI_V1, &api, sizeof(api)) == QT_NATIVE_OK);
    void *instance = NULL; qt_native_byte_span empty = {(const uint8_t *)"{}", 2};
    assert(api.create(empty, &instance) == QT_NATIVE_OK && instance);
    qt_native_host_call_v1 host = {QT_NATIVE_ABI_V1, sizeof(host), NULL, write_reply, NULL, not_cancelled, NULL};
    const char *request = "{\"lengths\":[2,3],\"angles\":[0,1.5707963267948966]}";
    qt_native_byte_span bytes = {(const uint8_t *)request, strlen(request)};
    assert(api.invoke(instance, bytes, &host) == QT_NATIVE_OK && replies == 1);
    reply[reply_len] = '\0'; double x, y;
    assert(sscanf(reply, "{\"x\":%lf,\"y\":%lf}", &x, &y) == 2);
    assert(fabs(x - 2.0) < 1e-12 && fabs(y - 3.0) < 1e-12);
    api.destroy(instance);
    return 0;
}
