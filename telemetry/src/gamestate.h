#pragma once

#include <cstdint>

// What the plugin reads from the game each tick. Natives only answer on a ViceHook script fiber.
struct GameState {
    bool ok = false;      // a player ped exists and the game answered
    uint64_t model = 0;   // 64-bit model key of the player ped
    bool male = false;    // the ped is male: a 32-bit model key cannot tell the two leads apart
    int hour = 0;
    int minute = 0;
    float x = 0;  // world position, for naming the place the player is at
    float y = 0;
};

GameState ReadGameState();
