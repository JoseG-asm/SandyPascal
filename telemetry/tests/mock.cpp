// A stand-in ViceHook.dll for the smoke test: exports the same names, answers the natives the plugin reads, and
// hands the registered script to the host. Never shipped.
#define VICEHOOK_BUILDING 1
#include "main.h"

#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <string>

namespace {

void (*g_script)(void) = nullptr;
uint64_t g_ret[16];
uint64_t g_args[16];
int g_argc = 0;
uint64_t g_native = 0;
int g_threads = 0;
bool g_mission = !GetEnvironmentVariableA("SP_SECOND",nullptr,0);
int g_hour = 14;
int g_minute = 32;
bool g_noFlow = false;
char g_notice[512];

void FakeLog(const char* fmt, ...) {
    char line[512];
    va_list args;
    va_start(args, fmt);
    vsnprintf(line, sizeof line, fmt, args);
    va_end(args);
    FILE* f = nullptr;
    if (fopen_s(&f, "FakeViceHook.log", "a") == 0 && f) {
        fprintf(f, "%s\n", line);
        fclose(f);
    }
}

}  // namespace

VH_API void scriptRegister(HMODULE, void (*main)()) { g_script = main; }
VH_API void scriptUnregister(HMODULE) { g_script = nullptr; }
VH_API void scriptWait(DWORD ms) { static int n; if(++n==2) ExitThread(0); }
VH_API void nativeInit(uint64_t id) {
    g_native = id;
    g_argc = 0;
}
VH_API void nativePush64(uint64_t cell) {
    if (g_argc < 16) g_args[g_argc++] = cell;
}
VH_API uint64_t* nativeCall() {
    std::memset(g_ret, 0, sizeof g_ret);
    switch (g_native) {
        case 0x6471F11FF69D8A77ull:  // PLAYER_PED_ID
            g_ret[0] = g_mission;
            g_ret[0]=1;g_ret[1] = 2;
            break;
        case 0x6DEF2C9A2589560Cull:  // GET_ENTITY_MODEL
            g_ret[0] = g_mission ? 0x6B13B6B43F959856ull : 0xFBF1DAE41545B75Dull;
            break;
        case 0x8B7745B99260A055ull:  // IS_PED_MALE
            g_ret[0] = g_mission;
            break;
        case 0x6C660BB25792A0F9ull: {  // GET_ENTITY_COORDS: x and y in one cell, z in the next
            // The Vice Regal Hotel in Washington Beach, Vice Beach: a place the location table knows.
            const float x = 1409.4f, y = 2803.2f;
            uint32_t packed[2];
            std::memcpy(packed, &x, sizeof x);
            std::memcpy(packed + 1, &y, sizeof y);
            uint64_t cell = 0;
            std::memcpy(&cell, packed, sizeof cell);
            g_ret[0] = cell;
            g_ret[1] = 0;
            break;
        }
        case 0x232797B2C6C7D147ull:  // SCRIPT_THREAD_ITERATOR_RESET
            g_threads = 0;
            break;
        case 0x817C8283C31C04E9ull:  // SCRIPT_THREAD_ITERATOR_GET_NEXT_THREAD_ID
            g_ret[0] = g_threads < 3 ? static_cast<uint64_t>(++g_threads) : 0xFFFFFFFFull;
            break;
        case 0xCA4D7C2F8DB34762ull:  // _GET_HASH_OF_THREAD: the mission's own script while it runs
            g_ret[0] = g_mission && g_args[0] == 2 ? 0x03DA4607ull : 0x99999999ull;
            break;
        case 0x3D4E6E6637D30DF7ull:  // GET_CLOCK_HOURS
            g_ret[0] = static_cast<uint64_t>(g_hour);
            break;
        case 0x47DC2440B1E9DDCEull:  // GET_CLOCK_MINUTES
            g_ret[0] = static_cast<uint64_t>(g_minute);
            break;
        default:
            break;
    }
    return g_ret;
}
VH_API BOOL nativeExists(uint64_t id) { return TRUE; }

VH_API int flowRun(const char* line, char* out, int cap) {
    if (g_noFlow) {
        snprintf(out, static_cast<size_t>(cap), "flow only knows build 1.0.2.1");
        return 0;
    }
    const char* head =
        "program 0x1234  runner type rec 0x10 (hash 0x20)  state rec 0x30  provider rec 0x40\n"
        "runner 0x50  state 0x60  active nodes 1  (runners: 0x50:1; the biggest is used)\n";
    std::string text = head;
    if (line && std::strstr(line, "active")) {
        text += "AA6777D0 9D6E8379 ";
        text += "8584206E ";
    } else if (line && std::strstr(line, "finished")) {
        text += "5C26B547 92396B93 ";
        text += "11111111 ";
    }
    snprintf(out, static_cast<size_t>(cap), "%s", text.c_str());
    return 1;
}


VH_API uint32_t getGameVersion(){return 1794606036u;}
extern "C" __declspec(dllexport) DWORD WINAPI fixture(void*){g_script();return 0;}


VH_API void* getGameBase(){return nullptr;}
