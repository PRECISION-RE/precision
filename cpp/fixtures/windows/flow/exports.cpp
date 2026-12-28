#include "functions.hpp"

// Callable entry for exported control-flow and TLS fixtures.
extern "C" __declspec(dllexport) int exported_flow(int seed) {
    return dense_switch(seed) + tls_step(seed) + string_lengths();
}
