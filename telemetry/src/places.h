#pragma once

#include <string>

// The named place nearest to a position.
struct Place {
    std::string landmark;  // the landmark's own name, e.g. "Jason's House"; empty when the player is not at one
    std::string label;     // the neighbourhood and the area it sits in, e.g. "Washington Beach, Vice Beach"
    float distance = -1;   // metres to the nearest landmark; negative when nothing is close enough to claim
};

Place NearestPlace(float x, float y);
