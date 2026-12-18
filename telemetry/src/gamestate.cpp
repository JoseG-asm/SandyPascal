#include "gamestate.h"

#include "natives.h"

namespace {

// GET_ENTITY_MODEL returns a 64-bit model key, but the NativeDB types it as a 32-bit hash, so the wrapper
// truncates it: call the native by id to keep all 64 bits.
uint64_t ModelOf(Entity entity) {
    nativeInit(0x6DEF2C9A2589560Cull);
    nativePush64(entity.a);
    nativePush64(entity.b);
    uint64_t* ret = nativeCall();
    return ret ? ret[0] : 0;
}

}  // namespace

GameState ReadGameState() {
    static uint64_t knownModel = 0;
    static bool knownMale = false;

    GameState st;
    Ped me = PLAYER::PLAYER_PED_ID();
    if (!me.valid()) return st;
    st.ok = true;
    st.model = ModelOf(me);
    if (st.model != knownModel) {  // the sex only has to be read when the player changes
        knownModel = st.model;
        knownMale = PED::IS_PED_MALE(me) != 0;
    }
    st.male = knownMale;
    Vector3 position = ENTITY::GET_ENTITY_COORDS(me, FALSE);
    st.x = position.x;
    st.y = position.y;
    st.hour = CLOCK::GET_CLOCK_HOURS();
    st.minute = CLOCK::GET_CLOCK_MINUTES();
    if (st.hour < 0 || st.hour > 23) st.hour = 0;
    if (st.minute < 0 || st.minute > 59) st.minute = 0;
    return st;
}
