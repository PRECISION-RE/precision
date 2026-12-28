param(
    [Parameter(Mandatory = $true)][string]$CommandLine,
    [Parameter(Mandatory = $true)][string]$IntegritySid,
    [int]$TimeoutSeconds = 60
)

# Owns the restricted child through completion and retains native and cleanup failures.
$ErrorActionPreference = 'Stop'
Add-Type -Path (Join-Path $PSScriptRoot 'restricted_launcher.cs')
$failureExitCode = 254
$millisecondsPerSecond = 1000
if ($TimeoutSeconds -lt 0 -or [long]$TimeoutSeconds * $millisecondsPerSecond -gt [int]::MaxValue) {
    throw [ArgumentOutOfRangeException]::new('TimeoutSeconds')
}
$outcome = [RestrictedLauncher]::Run($CommandLine, $IntegritySid, $TimeoutSeconds * $millisecondsPerSecond)
$diagnostic = [ordered]@{
    stage = $outcome.Stage.ToString()
    native_error = $outcome.NativeError
    process_id = $outcome.ProcessId
    child_exit = $outcome.ChildExit
    child_completed = $outcome.ChildCompleted
    cleanup_failures = @($outcome.CleanupFailures | ForEach-Object {
        [ordered]@{ stage = $_.Stage.ToString(); native_error = $_.NativeError }
    })
}
Write-Output ($diagnostic | ConvertTo-Json -Compress -Depth 4)
if ($outcome.Stage -ne [RestrictedLauncher+Stage]::ChildExited -or $outcome.CleanupFailures.Count -ne 0) {
    exit $failureExitCode
}
$signedExitCode = [BitConverter]::ToInt32([BitConverter]::GetBytes([uint32]$outcome.ChildExit), 0)
exit $signedExitCode
