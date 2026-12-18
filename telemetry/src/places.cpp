#include "places.h"

#include "places.inc"

namespace {

// Further than this from every landmark, the nearest name says nothing about where the player is (out at sea, up a
// mountain, in the middle of the Grassrivers): say nothing instead.
constexpr float kMaxDistance = 1500.0f;
// At a landmark, its own name is the answer ("Jason's House"); a street away, it is not.
constexpr float kAtLandmark = 60.0f;

}  // namespace

Place NearestPlace(float x, float y) {
    float best = kMaxDistance * kMaxDistance;
    unsigned bestName = 0;
    bool found = false;
    for (unsigned i = 0; i < kPlaceRowCount; i++) {
        const float dx = kPlaceRows[i].x - x;
        const float dy = kPlaceRows[i].y - y;
        const float distance = dx * dx + dy * dy;
        if (distance >= best) continue;
        best = distance;
        bestName = kPlaceRows[i].name;
        found = true;
    }
    Place place;
    if (!found) return place;
    const PlaceName& name = kPlaceNames[bestName];
    place.distance = sqrtf(best);
    place.label = name.district[0] ? std::string(name.district) + ", " + name.area : std::string(name.area);
    if (place.distance <= kAtLandmark && name.landmark[0]) place.landmark = name.landmark;
    return place;
}
