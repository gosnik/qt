// Test-only input method. The harness supplies an already connected private
// Wayland socket. Never discover a display or grab the user's keyboard.
#include "ime.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static struct wl_seat *seat;
static struct zwp_input_method_manager_v2 *manager;
static uint32_t serial;
static int active;

static void global(void *data, struct wl_registry *registry, uint32_t id,
                   const char *name, uint32_t version) {
    if (!strcmp(name, wl_seat_interface.name))
        seat = wl_registry_bind(registry, id, &wl_seat_interface, 1);
    if (!strcmp(name, zwp_input_method_manager_v2_interface.name))
        manager = wl_registry_bind(registry, id, &zwp_input_method_manager_v2_interface, 1);
}
static void removed(void *data, struct wl_registry *registry, uint32_t id) {}
static const struct wl_registry_listener globals = {global, removed};

typedef struct zwp_input_method_v2 Method;
static void activate(void *data, Method *ime) { active = 1; }
static void deactivate(void *data, Method *ime) { active = 0; }
static void surrounding(void *data, Method *ime, const char *text, uint32_t cursor,
                        uint32_t anchor) {}
static void cause(void *data, Method *ime, uint32_t reason) {}
static void content(void *data, Method *ime, uint32_t hint, uint32_t purpose) {}
static void done(void *data, Method *ime) { serial++; }
static void unavailable(void *data, Method *ime) { exit(2); }
static const struct zwp_input_method_v2_listener events = {
    activate, deactivate, surrounding, cause, content, done, unavailable
};

int main(int argc, char **argv) {
    if (argc != 2 || atoi(argv[1]) < 3) return 1;
    struct wl_display *display = wl_display_connect_to_fd(atoi(argv[1]));
    if (!display) return 1;
    struct wl_registry *registry = wl_display_get_registry(display);
    wl_registry_add_listener(registry, &globals, NULL);
    if (wl_display_roundtrip(display) < 0 || !seat || !manager) return 2;
    Method *ime = zwp_input_method_manager_v2_get_input_method(manager, seat);
    zwp_input_method_v2_add_listener(ime, &events, NULL);
    if (wl_display_roundtrip(display) < 0) return 3;
    puts("ready");
    fflush(stdout);
    int op;
    while ((op = getchar()) != EOF) {
        if (wl_display_roundtrip(display) < 0 || !active || !serial) return 4;
        const char *candidate = op == 'p' ? "にほん" : "";
        int bytes = strlen(candidate);
        zwp_input_method_v2_set_preedit_string(ime, candidate, bytes, bytes);
        if (op == 'c') zwp_input_method_v2_commit_string(ime, "日本");
        if (op == 'm') zwp_input_method_v2_commit_string(ime, "海\n\n霧");
        zwp_input_method_v2_commit(ime, serial);
        if (wl_display_roundtrip(display) < 0) return 5;
        printf("done %u\n", serial);
        fflush(stdout);
    }
    wl_display_disconnect(display);
    return 0;
}
