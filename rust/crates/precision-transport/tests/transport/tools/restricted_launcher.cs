using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

/// <summary>Native ownership of one restricted process and its token resources.</summary>
public static class RestrictedLauncher
{
    private const uint TokenAccess = 0x1 | 0x2 | 0x8 | 0x80;
    private const uint TokenAllAccess = 0xF01FF;
    private const int SecurityImpersonation = 2;
    private const int TokenPrimary = 1;
    private const uint IntegrityAttribute = 0x20;
    private const int TokenIntegrityLevel = 25;
    private const uint WaitObject = 0;
    private const uint WaitTimeout = 0x102;
    private const uint WaitFailed = 0xFFFFFFFF;
    private const uint InfiniteWait = 0xFFFFFFFF;
    private const uint TerminatedExit = 254;

    /// <summary>Primary acquisition, execution or completed-child stage.</summary>
    public enum Stage
    {
        /// <summary>Acquire a token handle for the current process.</summary>
        OpenToken,
        /// <summary>Acquire an owned primary token.</summary>
        DuplicateToken,
        /// <summary>Allocate the requested integrity SID.</summary>
        ConvertSid,
        /// <summary>Apply the requested integrity label.</summary>
        SetIntegrity,
        /// <summary>Create the owned restricted child.</summary>
        CreateChild,
        /// <summary>Wait for the created child.</summary>
        WaitChild,
        /// <summary>Requested completion deadline elapsed.</summary>
        Timeout,
        /// <summary>Read the completed child's native exit.</summary>
        QueryExit,
        /// <summary>Completion and native exit observed.</summary>
        ChildExited
    }

    /// <summary>Owned-child completion or native resource disposal failure.</summary>
    public enum CleanupStage
    {
        /// <summary>Observe child completion before termination.</summary>
        WaitBeforeTermination,
        /// <summary>Terminate the exact outstanding owned child.</summary>
        TerminateChild,
        /// <summary>Observe a possible concurrent exit after failed termination.</summary>
        WaitAfterFailedTermination,
        /// <summary>Observe completion after successful termination.</summary>
        WaitAfterTermination,
        /// <summary>Close the acquired child thread handle.</summary>
        CloseThread,
        /// <summary>Close the acquired child process handle.</summary>
        CloseProcess,
        /// <summary>Release the allocated integrity SID.</summary>
        FreeSid,
        /// <summary>Close the duplicated primary token handle.</summary>
        CloseLoweredToken,
        /// <summary>Close the opened current process token handle.</summary>
        CloseOriginalToken
    }

    /// <summary>One native cleanup failure retained alongside the primary outcome.</summary>
    public sealed class CleanupFailure
    {
        /// <summary>Failed cleanup operation.</summary>
        public CleanupStage Stage;
        /// <summary>Native error captured immediately after the failed operation.</summary>
        public int NativeError;
        /// <summary>Structured cleanup operation and its native error.</summary>
        public CleanupFailure(CleanupStage stage, int nativeError)
        { Stage = stage; NativeError = nativeError; }
    }

    /// <summary>Primary native result with exact child identity and independent cleanup failures.</summary>
    public sealed class Outcome
    {
        /// <summary>Last primary operation or completed-child state.</summary>
        public Stage Stage;
        /// <summary>Primary native error, zero when no native call failed.</summary>
        public int NativeError;
        /// <summary>Created child process identifier, zero before successful creation.</summary>
        public int ProcessId;
        /// <summary>Actual child exit code, absent unless its query succeeded.</summary>
        public uint? ChildExit;
        /// <summary>Completion observed through the exact created process handle.</summary>
        public bool ChildCompleted;
        /// <summary>Every failed cleanup operation retained in execution order.</summary>
        public readonly List<CleanupFailure> CleanupFailures = new List<CleanupFailure>();
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct SidAttributes { public IntPtr Sid; public uint Attributes; }
    [StructLayout(LayoutKind.Sequential)]
    private struct MandatoryLabel { public SidAttributes Label; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct StartupInfo
    {
        public int Size; public string Reserved; public string Desktop; public string Title;
        public int X, Y, XSize, YSize, XCountChars, YCountChars, FillAttribute, Flags;
        public short ShowWindow, ReservedSize; public IntPtr ReservedPointer, Input, Output, Error;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInformation
    {
        public IntPtr Process, Thread; public int ProcessId, ThreadId;
    }

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool DuplicateTokenEx(IntPtr token, uint access, IntPtr attributes, int level, int type, out IntPtr duplicate);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool ConvertStringSidToSidW(string sid, out IntPtr pointer);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool SetTokenInformation(IntPtr token, int informationClass, ref MandatoryLabel information, int length);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool CreateProcessAsUserW(IntPtr token, string application, StringBuilder command, IntPtr processAttributes, IntPtr threadAttributes, bool inherit, uint flags, IntPtr environment, string directory, ref StartupInfo startup, out ProcessInformation process);
    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern uint GetLengthSid(IntPtr sid);
    [DllImport("kernel32.dll")]
    private static extern IntPtr GetCurrentProcess();
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetExitCodeProcess(IntPtr process, out uint exitCode);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateProcess(IntPtr process, uint exitCode);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr LocalFree(IntPtr memory);

    private static void Close(ref IntPtr handle, CleanupStage resource, Outcome outcome)
    {
        if (handle == IntPtr.Zero) return;
        if (!CloseHandle(handle)) outcome.CleanupFailures.Add(new CleanupFailure(resource, Marshal.GetLastWin32Error()));
        handle = IntPtr.Zero;
    }

    private static void CompleteChild(ProcessInformation process, Outcome outcome)
    {
        uint observed = WaitForSingleObject(process.Process, 0);
        if (observed == WaitObject) { outcome.ChildCompleted = true; return; }
        if (observed == WaitFailed)
            outcome.CleanupFailures.Add(new CleanupFailure(CleanupStage.WaitBeforeTermination, Marshal.GetLastWin32Error()));
        if (!TerminateProcess(process.Process, TerminatedExit))
        {
            int terminationError = Marshal.GetLastWin32Error();
            uint raceCompletion = WaitForSingleObject(process.Process, 0);
            if (raceCompletion == WaitObject)
            { outcome.ChildCompleted = true; return; }
            if (raceCompletion == WaitFailed)
                outcome.CleanupFailures.Add(new CleanupFailure(CleanupStage.WaitAfterFailedTermination, Marshal.GetLastWin32Error()));
            outcome.CleanupFailures.Add(new CleanupFailure(CleanupStage.TerminateChild, terminationError));
            return;
        }
        uint completion = WaitForSingleObject(process.Process, InfiniteWait);
        if (completion == WaitObject) outcome.ChildCompleted = true;
        else outcome.CleanupFailures.Add(new CleanupFailure(CleanupStage.WaitAfterTermination, Marshal.GetLastWin32Error()));
    }

    /// <summary>Runs one restricted child and disposes acquired native resources before returning.</summary>
    /// <remarks>Owned-child completion precedes disposal; cleanup failures remain diagnostic.</remarks>
    public static Outcome Run(string command, string integritySid, int timeoutMilliseconds)
    {
        Outcome outcome = new Outcome();
        IntPtr token = IntPtr.Zero, lowered = IntPtr.Zero, sid = IntPtr.Zero;
        ProcessInformation process = new ProcessInformation();
        try
        {
            outcome.Stage = Stage.OpenToken;
            if (!OpenProcessToken(GetCurrentProcess(), TokenAccess, out token)) return Failed(outcome);
            outcome.Stage = Stage.DuplicateToken;
            if (!DuplicateTokenEx(token, TokenAllAccess, IntPtr.Zero, SecurityImpersonation, TokenPrimary, out lowered)) return Failed(outcome);
            outcome.Stage = Stage.ConvertSid;
            if (!ConvertStringSidToSidW(integritySid, out sid)) return Failed(outcome);
            MandatoryLabel label = new MandatoryLabel();
            label.Label.Sid = sid;
            label.Label.Attributes = IntegrityAttribute;
            outcome.Stage = Stage.SetIntegrity;
            if (!SetTokenInformation(lowered, TokenIntegrityLevel, ref label, checked(Marshal.SizeOf(label) + (int)GetLengthSid(sid)))) return Failed(outcome);
            StartupInfo startup = new StartupInfo();
            startup.Size = Marshal.SizeOf(startup);
            outcome.Stage = Stage.CreateChild;
            if (!CreateProcessAsUserW(lowered, null, new StringBuilder(command), IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, null, ref startup, out process)) return Failed(outcome);
            outcome.ProcessId = process.ProcessId;
            outcome.Stage = Stage.WaitChild;
            uint wait = WaitForSingleObject(process.Process, checked((uint)timeoutMilliseconds));
            if (wait == WaitTimeout) { outcome.Stage = Stage.Timeout; return outcome; }
            if (wait == WaitFailed) return Failed(outcome);
            if (wait != WaitObject) throw new InvalidOperationException("Unexpected process wait result: " + wait);
            outcome.ChildCompleted = true;
            outcome.Stage = Stage.QueryExit;
            uint exitCode;
            if (!GetExitCodeProcess(process.Process, out exitCode)) return Failed(outcome);
            outcome.ChildExit = exitCode;
            outcome.Stage = Stage.ChildExited;
            return outcome;
        }
        finally
        {
            if (process.Process != IntPtr.Zero && !outcome.ChildCompleted) CompleteChild(process, outcome);
            Close(ref process.Thread, CleanupStage.CloseThread, outcome);
            Close(ref process.Process, CleanupStage.CloseProcess, outcome);
            if (sid != IntPtr.Zero)
            {
                if (LocalFree(sid) != IntPtr.Zero) outcome.CleanupFailures.Add(new CleanupFailure(CleanupStage.FreeSid, Marshal.GetLastWin32Error()));
                sid = IntPtr.Zero;
            }
            Close(ref lowered, CleanupStage.CloseLoweredToken, outcome);
            Close(ref token, CleanupStage.CloseOriginalToken, outcome);
        }
    }

    private static Outcome Failed(Outcome outcome)
    {
        outcome.NativeError = Marshal.GetLastWin32Error();
        return outcome;
    }
}
