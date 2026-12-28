param(
    [Parameter(Mandatory = $true)][string]$Name,
    [int]$WaitMilliseconds = 30000
)
# Listens on a named pipe as a program that is not the daemon, and reports how far it may act as the client that
# connects. It writes `listening` once the name is taken, then `level=` and the impersonation level it was given:
# Anonymous when the system refuses to open the token of the client, else the level of that token.
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.Principal;

public static class PipeImpersonation
{
    private const uint TokenQuery = 0x0008;
    private const int CannotOpenAnonymousToken = 1347;

    [DllImport("kernel32.dll")]
    private static extern IntPtr GetCurrentThread();

    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(IntPtr handle);

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool OpenThreadToken(IntPtr thread, uint access, bool openAsSelf, out IntPtr token);

    public static string Level(NamedPipeServerStream pipe)
    {
        string level = "none";
        pipe.RunAsClient(() =>
        {
            IntPtr token;
            if (!OpenThreadToken(GetCurrentThread(), TokenQuery, true, out token))
            {
                int error = Marshal.GetLastWin32Error();
                level = error == CannotOpenAnonymousToken ? "Anonymous" : "error " + error;
                return;
            }
            try
            {
                using (var identity = new WindowsIdentity(token))
                {
                    level = identity.ImpersonationLevel.ToString();
                }
            }
            finally
            {
                CloseHandle(token);
            }
        });
        return level;
    }
}
'@ -ReferencedAssemblies System.Core

$pipe = New-Object System.IO.Pipes.NamedPipeServerStream(
    $Name,
    [System.IO.Pipes.PipeDirection]::InOut,
    1,
    [System.IO.Pipes.PipeTransmissionMode]::Byte,
    [System.IO.Pipes.PipeOptions]::Asynchronous)
try {
    [Console]::Out.WriteLine('listening')
    [Console]::Out.Flush()
    if (-not $pipe.WaitForConnectionAsync().Wait($WaitMilliseconds)) {
        throw 'no client connected'
    }
    # The system allows impersonation once data of the client was read.
    $buffer = New-Object byte[] 1
    $read = $pipe.ReadAsync($buffer, 0, 1)
    if (-not $read.Wait($WaitMilliseconds) -or $read.Result -ne 1) {
        throw 'the test client sent no data'
    }
    [Console]::Out.WriteLine('level=' + [PipeImpersonation]::Level($pipe))
} finally {
    $pipe.Dispose()
}
