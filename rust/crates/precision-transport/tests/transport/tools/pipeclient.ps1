param(
    [Parameter(Mandatory = $true)][string]$Name,
    [Parameter(Mandatory = $true)][string]$ResultFile
)
# Connects to a named pipe as a client and writes the outcome to a file: a code, then the exception when there is
# one. Codes: 0 connected, 5 access denied, 7 timed out, 8 other input or output error, 9 anything else.
$code = 9
$detail = ''
$client = $null
try {
    $client = New-Object System.IO.Pipes.NamedPipeClientStream('.', $Name, [System.IO.Pipes.PipeDirection]::InOut)
    $client.Connect(5000)
    $code = 0
} catch [System.UnauthorizedAccessException] {
    $code = 5
    $detail = $_.Exception.ToString()
} catch [System.TimeoutException] {
    $code = 7
    $detail = $_.Exception.ToString()
} catch [System.IO.IOException] {
    $code = 8
    $detail = $_.Exception.ToString()
} catch {
    $detail = $_.Exception.ToString()
} finally {
    if ($null -ne $client) {
        $client.Dispose()
    }
}
Set-Content -Path $ResultFile -Value ("code=" + $code + "`n" + $detail)
exit $code
