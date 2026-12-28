param([Parameter(Mandatory=$true)][string]$Path)
$ErrorActionPreference = 'Stop'
$directory = New-Object System.IO.DirectoryInfo($Path)
$security = $directory.GetAccessControl()
$owner = $security.GetOwner([System.Security.Principal.SecurityIdentifier])
$rule = New-Object System.Security.AccessControl.FileSystemAccessRule($owner, 'TakeOwnership', 'Allow')
$security.AddAccessRule($rule)
$directory.SetAccessControl($security)
Write-Output 'label-rights=granted'
