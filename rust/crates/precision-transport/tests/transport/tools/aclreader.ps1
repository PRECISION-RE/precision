param([Parameter(Mandatory = $true)][string]$Name, [uint32]$Access = 0x20000)
# Reads the owner, the discretionary list and the mandatory label of a named pipe through the Windows security API,
# without any code of Precision. Prints one line per fact.
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
public static class PipeAcl {
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern SafeFileHandle CreateFileW(string name, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
    [DllImport("advapi32.dll")]
    static extern uint GetSecurityInfo(SafeFileHandle handle, int objectType, uint info, out IntPtr owner, out IntPtr group, out IntPtr dacl, out IntPtr sacl, out IntPtr descriptor);
    [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool ConvertSecurityDescriptorToStringSecurityDescriptorW(IntPtr descriptor, uint revision, uint info, out IntPtr text, out uint length);
    [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr memory);
    public static string Read(string pipe, uint access, out int error) {
        error = 0;
        SafeFileHandle handle = CreateFileW(@"\\.\pipe\" + pipe, access, 3, IntPtr.Zero, 3, 0, IntPtr.Zero);
        if (handle.IsInvalid) { error = Marshal.GetLastWin32Error(); return null; }
        using (handle) {
            IntPtr owner, group, dacl, sacl, descriptor;
            uint status = GetSecurityInfo(handle, 6, 0x17, out owner, out group, out dacl, out sacl, out descriptor);
            if (status != 0) { error = (int)status; return null; }
            IntPtr text; uint length;
            if (!ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, 1, 0x17, out text, out length)) { error = Marshal.GetLastWin32Error(); return null; }
            string sddl = Marshal.PtrToStringUni(text);
            LocalFree(text); LocalFree(descriptor);
            return sddl;
        }
    }
}
"@
$err = 0
$sddl = [PipeAcl]::Read($Name, $Access, [ref]$err)
if ($null -eq $sddl) { Write-Output ("READ-FAILED win32_error=" + $err); exit 1 }
$sd = New-Object System.Security.AccessControl.RawSecurityDescriptor($sddl)
Write-Output ("owner=" + $sd.Owner.Value)
Write-Output ("dacl_protected=" + (($sd.ControlFlags -band [System.Security.AccessControl.ControlFlags]::DiscretionaryAclProtected) -ne 0))
foreach ($ace in $sd.DiscretionaryAcl) {
    Write-Output ("dacl_ace type=" + $ace.AceType + " sid=" + $ace.SecurityIdentifier.Value + " mask=0x" + $ace.AccessMask.ToString('X8'))
}
foreach ($ace in $sd.SystemAcl) {
    $opaque = $ace.GetOpaque()
    $mask = [BitConverter]::ToUInt32($opaque, 0)
    $sidBytes = New-Object byte[] ($opaque.Length - 4)
    [Array]::Copy($opaque, 4, $sidBytes, 0, $sidBytes.Length)
    $sid = New-Object System.Security.Principal.SecurityIdentifier($sidBytes, 0)
    Write-Output ("sacl_ace type=0x" + ([int]$ace.AceType).ToString('X2') + " mask=0x" + $mask.ToString('X8') + " label_sid=" + $sid.Value)
}
