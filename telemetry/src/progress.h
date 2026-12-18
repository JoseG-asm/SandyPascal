#pragma once

#include <string>
#include <vector>

// How much of the story the save has finished, read through ViceHook's `flow` command: the flow's finished nodes,
// counted over the distinct mission names in it.
struct StoryProgress {
    std::string mission;  // a mission whose own script is running and whose flow node is active; empty otherwise
    int done = 0;         // distinct mission titles in the finished dictionary
    int total = 0;        // distinct mission titles in the flow
    bool available = false;
};

class StoryTracker {
public:
    StoryTracker();

    void PollFinished();  // script fiber only; the finished flow nodes
    void PollMission();   // script fiber only; which mission, if any, is running right now
    const StoryProgress& Get() const { return state_; }

    // Reads that came back empty one after another: the caller backs off instead of scanning the heaps again at
    // the same rate (the flow is not there yet at the main menu, for one).
    int Failures() const { return failures_; }

    // FALSE when the flow cannot be read on this build: `flow` only knows 1.0.2.1, and a build of ViceHook
    // older than 0.6.0 has no flowRun.
    bool CanQuery() const;

private:
    std::vector<const char*> titles_;
    std::vector<char> done_;
    StoryProgress state_;
    int failures_ = 0;
};
