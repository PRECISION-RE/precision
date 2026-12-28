#pragma once

#include "pair.hpp"
#include <cstdarg>
#include <cstdlib>
#include <cstring>
#include <cwchar>

inline constexpr char ASCII_MARKER[] = "precision-fixture";
inline constexpr wchar_t WIDE_MARKER[] = L"wide";
inline thread_local int thread_counter = 1;

extern "C" __declspec(dllexport) __declspec(noinline)
inline int __cdecl cdecl_sum(int first, int second) { return first + second; }

extern "C" __declspec(dllexport) __declspec(noinline)
inline int __stdcall stdcall_sum(int first, int second) { return first + second; }

extern "C" __declspec(dllexport) __declspec(noinline)
inline int __fastcall fastcall_sum(int first, int second) { return first + second; }

__declspec(dllexport) __declspec(noinline)
inline FlowPair __vectorcall vector_pair(int first, int second) {
    return {first, second};
}

extern "C" __declspec(dllexport) __declspec(noinline)
inline int default_sum(int first, int second) { return first + second; }

extern "C" __declspec(dllexport) __declspec(noinline)
inline int __cdecl variadic_sum(int count, ...) {
    va_list arguments;
    va_start(arguments, count);
    int total = 0;
    for (int index = 0; index < count; ++index) {
        total += va_arg(arguments, int);
    }
    va_end(arguments);
    return total;
}

extern "C" __declspec(dllexport) __declspec(noinline)
inline int identical_first(int value) { return value * 3 + 5; }

extern "C" __declspec(dllexport) __declspec(noinline)
inline int identical_second(int value) { return value * 3 + 5; }

extern "C" __declspec(dllexport) __declspec(noinline)
inline int dense_switch(int value) {
    switch (value) {
    case 0: return 17;
    case 1: return 9;
    case 2: return 43;
    case 3: return 12;
    case 4: return 67;
    case 5: return 26;
    case 6: return 5;
    case 7: return 31;
    case 8: return 81;
    case 9: return 22;
    default: return -1;
    }
}

extern "C" __declspec(dllexport) __declspec(noinline)
inline int sparse_switch(int value) {
    switch (value) {
    case -103: return 1;
    case 7: return 2;
    case 313: return 3;
    case 65537: return 4;
    default: return 0;
    }
}

extern "C" __declspec(dllexport) __declspec(noinline)
inline int tail_call(int value) { return identical_first(value); }

extern "C" {
[[noreturn]] __declspec(dllexport) __declspec(noinline)
inline void terminate_path(int status) { std::exit(status); }
}

extern "C" __declspec(dllexport) __declspec(noinline)
inline int string_lengths() {
    return static_cast<int>(std::strlen(ASCII_MARKER) + std::wcslen(WIDE_MARKER) + 1);
}

extern "C" __declspec(dllexport) __declspec(noinline)
inline int tls_step(int value) { return thread_counter += value; }
