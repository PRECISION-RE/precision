param([Parameter(Mandatory = $true)][string]$Path)
# Reads file or directory ownership and access rules through independent .NET security APIs.
# Prints the owner, inheritance protection and each access rule on separate lines.
if ([System.IO.Directory]::Exists($Path)) {
    $acl = (New-Object System.IO.DirectoryInfo($Path)).GetAccessControl()
} else {
    $acl = (New-Object System.IO.FileInfo($Path)).GetAccessControl()
}
Write-Output ("owner=" + $acl.GetOwner([System.Security.Principal.SecurityIdentifier]).Value)
Write-Output ("inheritance_blocked=" + $acl.AreAccessRulesProtected)
foreach ($rule in $acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])) {
    Write-Output ("ace type=" + $rule.AccessControlType + " sid=" + $rule.IdentityReference.Value + " rights=" + $rule.FileSystemRights + " inherited=" + $rule.IsInherited)
}
