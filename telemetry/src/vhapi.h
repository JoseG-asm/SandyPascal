#pragma once

#include <windows.h>
#include <cstdint>

// ViceHook exports looked up at runtime so the plugin also loads under builds that predate them: an import
// that the loaded ViceHook.dll does not have would stop the whole DLL from loading.
namespace vhapi {

using GetLayerNameFn = int (*)(char* out, int cap);
using FlowRunFn = int (*)(const char* line, char* out, int cap);
using GetGameVersionFn = uint32_t (*)();

void Load();

extern GetLayerNameFn getLayerName;    // since 0.7.0
extern FlowRunFn flowRun;              // since 0.6.0
extern GetGameVersionFn getGameVersion;

}  // namespace vhapi
