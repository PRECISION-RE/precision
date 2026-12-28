/* Structured exception scopes for the SEH4 and SEH3 scope-table cross-checks.
 *
 * Built as 32-bit x86 with /GS (SEH4 cookie frames) and without it (SEH3 frames).
 * No headers: the exception filter constants are spelled out where they are used.
 */

#define EXCEPTION_EXECUTE_HANDLER 1
#define EXCEPTION_CONTINUE_SEARCH 0

volatile int seh_sink;

/* An access violation from a null write is caught by an exception scope. */
__declspec(noinline) int seh_catch_filter(int value)
{
    int result = 0;
    __try {
        int *target = (int *)(unsigned int)(value & 0);
        *target = value;
        result = 1;
    }
    __except (EXCEPTION_EXECUTE_HANDLER) {
        result = 2;
    }
    return result;
}

/* A __finally scope runs on both the normal and the exceptional exit. */
__declspec(noinline) int seh_finally(int value)
{
    int result = value;
    __try {
        result = result + 1;
    }
    __finally {
        seh_sink = result;
    }
    return result;
}

/* A nested pair of scopes: a finally inside a guarded body with a filter. */
__declspec(noinline) int seh_nested(int value)
{
    int result = 0;
    __try {
        __try {
            result = value / (value - value + 1);
        }
        __finally {
            seh_sink = value;
        }
    }
    __except (EXCEPTION_CONTINUE_SEARCH) {
        result = -1;
    }
    return result;
}

int seh_entry(int value)
{
    return seh_catch_filter(value) + seh_finally(value) + seh_nested(value);
}
