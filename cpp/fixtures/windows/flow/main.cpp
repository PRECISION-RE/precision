#include "functions.hpp"
#include <cstdio>

int __cdecl main(int argument_count, char** arguments) {
    if (argument_count == 2 && std::strcmp(arguments[1], "exit") == 0) {
        std::puts("flow: noreturn=0");
        terminate_path(0);
    }
    if (argument_count != 2) { return 1; }
    const int seed = static_cast<int>(std::strtol(arguments[1], nullptr, 10));
    if (seed != 7) { return 1; }
    const int calls = cdecl_sum(seed, 1) + stdcall_sum(seed, 2)
        + fastcall_sum(seed, 3) + variadic_sum(2, seed, 1) + default_sum(seed, 0);
    const FlowPair pair = vector_pair(seed, 3);
    const int branch = dense_switch(seed);
    const int tls = tls_step(seed);
    const int strings = string_lengths();
    if (calls != 42 || branch != 31 || tls != 8 || strings != 22
        || pair.first != 7 || pair.second != 3 || sparse_switch(seed) != 2
        || identical_first(seed) != 26 || identical_second(seed) != 26
        || tail_call(seed) != 26) {
        return 1;
    }
    std::printf("flow: switch=%d calls=%d tls=%d strings=%d\n",
        branch, calls, tls, strings);
    return 0;
}
