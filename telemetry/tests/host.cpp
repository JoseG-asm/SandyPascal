#include <windows.h>
#include <cstdio>
int main(int argc,char** argv){
    SetEnvironmentVariableW(L"SP_SECOND",argc==2?L"1":nullptr);
    SetEnvironmentVariableW(L"SP_TELEMETRY",L".\\status.json");
    auto hook=LoadLibraryW(L".\\ViceHook.dll");
    if(!hook || !LoadLibraryW(L".\\SandyTelemetry.asi"))return 1;
    auto start=(LPTHREAD_START_ROUTINE)GetProcAddress(hook,"fixture");
    if(!start)return 2;
    HANDLE thread=CreateThread(nullptr,0,start,nullptr,0,nullptr);
    if(WaitForSingleObject(thread,3000)!=WAIT_OBJECT_0)return 3;
    printf("scene-%lu.json\n",GetCurrentProcessId());
}
