param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WindowProbe {
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
}
'@
function Wait-Until([scriptblock]$Condition) {
    $limit = [DateTime]::UtcNow.AddSeconds(25)
    do {
        if (& $Condition) { return }
        if ($app.HasExited) { throw "Process exited: $($app.ExitCode)" }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $limit)
    throw 'Window did not become ready in time.'
}

$app = Start-Process -FilePath $Executable -PassThru
try {
    Wait-Until { $app.Refresh(); $app.MainWindowHandle -ne [IntPtr]::Zero }
    $window = $app.MainWindowHandle
    $refresh = [WindowProbe]::GetDlgItem($window, 101)
    $copy = [WindowProbe]::GetDlgItem($window, 102)
    if ($refresh -eq 0 -or $copy -eq 0) { throw 'Expected buttons were missing.' }
    Wait-Until { [WindowProbe]::IsWindowEnabled($copy) }
    [void][WindowProbe]::SendMessageW($refresh, 0xF5, 0, 0) # BM_CLICK
    Wait-Until { [WindowProbe]::IsWindowEnabled($refresh) }
    [void][WindowProbe]::SendMessageW($copy, 0xF5, 0, 0)
    $report = Get-Clipboard -Raw
    foreach ($field in @('PC Specs Checker', $env:COMPUTERNAME, 'Процессор:', 'Видеокарта:', 'Оперативная память:', 'Система:')) {
        if (!$report -or !$report.Contains($field)) { throw "Missing field: $field" }
    }
    if ($report -notmatch 'Логические процессоры: [1-9]' -or $report -notmatch 'Оперативная память: [1-9]') {
        throw 'Missing processor or memory data.'
    }
    [void]$app.CloseMainWindow()
    if (!$app.WaitForExit(5000) -or $app.ExitCode -ne 0) { throw 'Application did not close normally.' }
} finally {
    if (!$app.HasExited) { $app.Kill() }
}
