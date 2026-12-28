#pragma once

// Observable stack unwinding through a typed catch.
class Guard {
public:
    explicit Guard(int& count) : count_(count) {}
    ~Guard() { ++count_; }
private:
    int& count_;
};
