param([Parameter(Mandatory=$true)][string]$Path)
$ErrorActionPreference = 'Stop'
$item = if ([System.IO.Directory]::Exists($Path)) {
    New-Object System.IO.DirectoryInfo($Path)
} else {
    New-Object System.IO.FileInfo($Path)
}
$security = $item.GetAccessControl()
$everyone = New-Object System.Security.Principal.SecurityIdentifier('S-1-1-0')
$rule = New-Object System.Security.AccessControl.FileSystemAccessRule($everyone, 'FullControl', 'Allow')
$security.AddAccessRule($rule)
$item.SetAccessControl($security)
Write-Output 'foreign-grant=added'
