param([Parameter(Mandatory = $true)][string]$Name)
# Opens a named pipe with each access right in turn and prints the Windows error of each open; 0 means it opened.
# A pipe whose instances are all busy is retried, since the server needs a moment to make a new instance.
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.Win32.SafeHandles;
public static class PipeOpen {
    const int PipeBusy = 231;
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    public static int Open(string pipe, uint access) {
        for (int attempt = 0; attempt < 100; attempt++) {
            SafeFileHandle handle = CreateFileW(@"\\.\pipe\" + pipe, access, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
            if (!handle.IsInvalid) { handle.Dispose(); return 0; }
            int error = Marshal.GetLastWin32Error();
            if (error != PipeBusy) { return error; }
            Thread.Sleep(50);
        }
        return PipeBusy;
    }
}
"@
$rights = [ordered]@{
    'READ_CONTROL' = [uint32]0x20000
    'WRITE_DAC' = [uint32]0x40000
    'WRITE_OWNER' = [uint32]0x80000
    'DELETE' = [uint32]0x10000
    'CLIENT_RIGHTS' = [uint32]0x0012019F
    'GENERIC_ALL' = [uint32]0x10000000
}
foreach ($right in $rights.Keys) {
    Write-Output ($right + "=" + [PipeOpen]::Open($Name, $rights[$right]))
}
