#include <cstdio>

extern "C" __declspec(dllimport) int exported_flow(int seed);

int main() {
    const int value = exported_flow(7);
    if (value != 61) { return 1; }
    std::printf("dll: value=%d\n", value);
    return 0;
}
