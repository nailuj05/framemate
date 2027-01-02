// framemate-gaze: prints where the wearer of the Steam Frame is looking.
//
// The agent (crates/agent/src/gaze.rs) runs this while the mirror's gaze highlight is on.
// SteamVR hands gaze to any application, but only through its client library, a glibc shared
// object the agent's static binary can't load. So this is a separate, dynamically linked
// program: it connects as a background application (which never starts SteamVR), reads, and
// writes lines to stdout. It takes no input and writes nothing else anywhere.
//
//   framemate-gaze <path to SteamVR's libopenvr_api.so>
//
// Output, one line each:
//   view <width> <height> <mode> <cropped> <left> <right> <top> <bottom>
//        once: SteamVR's headset view (what the mirror shows) and the left eye's raw projection
//   g <x> <y>   gaze of the left eye in its normalised device coordinates
//   n           no valid gaze right now (headset off, eyes closed); repeated once a second
//   err <text>  can't run, or SteamVR is shutting down; the process exits with status 1
//
// It exits when stdout closes, i.e. when the agent drops it. It never reconnects: when SteamVR
// goes away it exits, and the agent starts a new one.

#define _POSIX_C_SOURCE 200809L

#include <dlfcn.h>
#include <signal.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#include "openvr/openvr_capi.h"

#define RATE_HZ 60

// The header only declares these for C++ and Windows.
typedef intptr_t (*init_fn)(EVRInitError *error, EVRApplicationType type);
typedef void (*shutdown_fn)(void);
typedef intptr_t (*interface_fn)(const char *version, EVRInitError *error);
typedef const char *(*describe_fn)(EVRInitError error);

// A closed pipe means the agent is gone.
static void emit(const char *format, ...) {
    va_list args;
    va_start(args, format);
    int written = vprintf(format, args);
    va_end(args);
    if (written < 0 || fflush(stdout) != 0) {
        exit(0);
    }
}

static void fail(const char *format, ...) {
    va_list args;
    va_start(args, format);
    fputs("err ", stdout);
    vprintf(format, args);
    va_end(args);
    putchar('\n');
    fflush(stdout);
    exit(1);
}

static void *symbol(void *library, const char *name) {
    void *address = dlsym(library, name);
    if (!address) {
        fail("SteamVR's client library has no %s", name);
    }
    return address;
}

// The C function table for an interface, e.g. "FnTable:IVRSystem_026". Tables are versioned by
// that name: a SteamVR that still knows it keeps the layout in openvr_capi.h.
static void *table(interface_fn get_interface, const char *version) {
    char name[64];
    snprintf(name, sizeof name, "FnTable:%s", version);
    EVRInitError error = EVRInitError_VRInitError_None;
    void *functions = (void *)get_interface(name, &error);
    if (!functions || error != EVRInitError_VRInitError_None) {
        fail("SteamVR doesn't offer %s (error %d)", version, (int)error);
    }
    return functions;
}

int main(int argc, char **argv) {
    if (argc != 2) {
        fail("usage: framemate-gaze <path to libopenvr_api.so>");
    }
    // The agent ignores SIGPIPE and children inherit that; a failed write ends us instead.
    signal(SIGPIPE, SIG_IGN);

    void *library = dlopen(argv[1], RTLD_NOW);
    if (!library) {
        fail("can't load SteamVR's client library: %s", dlerror());
    }
    init_fn init = (init_fn)symbol(library, "VR_InitInternal");
    shutdown_fn shutdown = (shutdown_fn)symbol(library, "VR_ShutdownInternal");
    interface_fn get_interface = (interface_fn)symbol(library, "VR_GetGenericInterface");
    describe_fn describe = (describe_fn)symbol(library, "VR_GetVRInitErrorAsEnglishDescription");

    EVRInitError error = EVRInitError_VRInitError_None;
    init(&error, EVRApplicationType_VRApplication_Background);
    if (error != EVRInitError_VRInitError_None) {
        fail("can't connect to SteamVR: %s (%d)", describe(error), (int)error);
    }
    atexit(shutdown);

    struct VR_IVRSystem_FnTable *system = table(get_interface, IVRSystem_Version);
    struct VR_IVRHeadsetView_FnTable *view = table(get_interface, IVRHeadsetView_Version);

    float left, right, top, bottom;
    system->GetProjectionRaw(EVREye_Eye_Left, &left, &right, &top, &bottom);
    uint32_t width = 0, height = 0;
    view->GetHeadsetViewSize(&width, &height);
    emit("view %u %u %d %d %.6f %.6f %.6f %.6f\n", (unsigned)width, (unsigned)height,
         (int)view->GetHeadsetViewMode(), view->GetHeadsetViewCropped() ? 1 : 0,
         (double)left, (double)right, (double)top, (double)bottom);

    const struct timespec interval = {.tv_sec = 0, .tv_nsec = 1000000000L / RATE_HZ};
    // Without gaze there is still a line a second, or a closed pipe would go unnoticed.
    int quiet = RATE_HZ;
    for (;;) {
        // SteamVR tells its applications before it exits or restarts. Its connection is of no
        // use afterwards, so leave; the agent starts a fresh helper once SteamVR is back.
        struct VREvent_t event;
        while (system->PollNextEvent(&event, sizeof event)) {
            if (event.eventType == EVREventType_VREvent_Quit) {
                system->AcknowledgeQuit_Exiting();
                fail("SteamVR is shutting down");
            }
        }

        struct HmdVector2_t gaze_left, gaze_right;
        if (system->GetEyeTrackedFoveationCenter(&gaze_left, &gaze_right)) {
            quiet = RATE_HZ;
            emit("g %.5f %.5f\n", (double)gaze_left.v[0], (double)gaze_left.v[1]);
        } else if (++quiet >= RATE_HZ) {
            quiet = 0;
            emit("n\n");
        }
        nanosleep(&interval, NULL);
    }
}
