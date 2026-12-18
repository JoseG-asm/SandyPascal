#include "vhapi.h"

#include "main.h"

namespace vhapi {

GetLayerNameFn getLayerName = nullptr;
FlowRunFn flowRun = nullptr;
GetGameVersionFn getGameVersion = nullptr;

void Load() {
    HMODULE hook = GetModuleHandleW(L"ViceHook.dll");
    if (!hook) return;
    getLayerName = reinterpret_cast<GetLayerNameFn>(GetProcAddress(hook, "getLayerName"));
    flowRun = reinterpret_cast<FlowRunFn>(GetProcAddress(hook, "flowRun"));
    getGameVersion = reinterpret_cast<GetGameVersionFn>(GetProcAddress(hook, "getGameVersion"));
}

}  // namespace vhapi
