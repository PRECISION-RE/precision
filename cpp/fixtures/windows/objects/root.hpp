#pragma once

// Shared polymorphic base for the virtual-inheritance diamond.
class Root {
public:
    explicit Root(int seed) : value(seed) {}
    virtual ~Root() = default;
    virtual int evaluate() const { return value; }
    int value;
};
