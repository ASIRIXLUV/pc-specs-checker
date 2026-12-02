param([Parameter(Mandatory)][string]$Executable, [string]$PreviewDirectory)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Probe {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out Rect rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern int GetWindowRgn(IntPtr hwnd,IntPtr region);
    [DllImport("gdi32.dll")] public static extern IntPtr CreateRectRgn(int left,int top,int right,int bottom);
    [DllImport("gdi32.dll")] public static extern bool PtInRegion(IntPtr region,int x,int y);
    [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr obj);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr wp, IntPtr lp);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
}
'@
function Wait-Until([scriptblock]$Condition) {
    $limit = [DateTime]::UtcNow.AddSeconds(35)
    do {
        if (& $Condition) { return }
        if ($app.HasExited) { throw "Process exited: $($app.ExitCode)" }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $limit)
    throw "Timed out waiting for: $Condition"
}
function Save-Preview([string]$Name) {
    if (!$PreviewDirectory) { return }
    Add-Type -AssemblyName System.Drawing
    $null = New-Item -ItemType Directory -Force -Path $PreviewDirectory
    $r = [Probe+Rect]::new()
    [void][Probe]::GetClientRect($window,[ref]$r)
    $bmp = [Drawing.Bitmap]::new($r.Right,$r.Bottom)
    $g = [Drawing.Graphics]::FromImage($bmp)
    try {
        $dc = $g.GetHdc()
        try {
            if (![Probe]::PrintWindow($window,$dc,1)) { throw 'Window capture failed.' }
        } finally { $g.ReleaseHdc($dc) }
        $bmp.Save((Join-Path $PreviewDirectory "$Name.png"), [Drawing.Imaging.ImageFormat]::Png)
    } finally { $g.Dispose(); $bmp.Dispose() }
}
function Test-CircularStart {
    $r = [Probe+Rect]::new()
    [void][Probe]::GetClientRect($start,[ref]$r)
    if ($r.Right -ne $r.Bottom) { throw 'Start control lost its circular proportions.' }
    $region = [Probe]::CreateRectRgn(0,0,1,1)
    try {
        if ([Probe]::GetWindowRgn($start,$region) -le 0 -or [Probe]::PtInRegion($region,1,1) -or
            ![Probe]::PtInRegion($region,[int]($r.Right/2),[int]($r.Bottom/2))) { throw 'Incorrect circular hit area.' }
    } finally { [void][Probe]::DeleteObject($region) }
}
function Click([IntPtr]$Control) {
    [void][Probe]::SendMessageW($Control, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero)
}
function Rows { [Probe]::SendMessageW($list,0x18B,[IntPtr]::Zero,[IntPtr]::Zero).ToInt32() }
function SaveDialog {
    [void][Probe]::PostMessageW($window,0x111,104,0)
    Wait-Until { [Probe]::FindWindowW('#32770','Сохранить отчёт') -ne [IntPtr]::Zero }
    return [Probe]::FindWindowW('#32770','Сохранить отчёт')
}
$app = Start-Process -FilePath $Executable -PassThru
try {
    Wait-Until { $app.Refresh(); $app.MainWindowHandle -ne [IntPtr]::Zero }
    $window = $app.MainWindowHandle
    $start = [Probe]::GetDlgItem($window,103)
    $refresh = [Probe]::GetDlgItem($window,101)
    $copy = [Probe]::GetDlgItem($window,102)
    $save = [Probe]::GetDlgItem($window,104)
    $list = [Probe]::GetDlgItem($window,105)
    foreach ($item in @($start,$refresh,$copy,$save,$list)) {
        if ($item -eq [IntPtr]::Zero) { throw 'Missing control.' }
    }
    Start-Sleep -Milliseconds 500
    if (![Probe]::IsWindowVisible($start) -or [Probe]::IsWindowVisible($list) -or (Rows) -ne 0) { throw 'Expected the initial start screen.' }
    $initialSize = [Probe+Rect]::new()
    [void][Probe]::GetClientRect($window,[ref]$initialSize)
    if ($initialSize.Right -lt 2 * $initialSize.Bottom) { throw "Expected a compact launch window." }
    Test-CircularStart
    Save-Preview "start"
    Click $start
    Wait-Until { [Probe]::IsWindowVisible($list) -and (Rows) -ge 6 }
    if ([Probe]::IsWindowVisible($start) -or ![Probe]::IsWindowVisible($save)) { throw 'Incorrect results screen.' }
    $resultSize = [Probe+Rect]::new()
    [void][Probe]::GetClientRect($window,[ref]$resultSize)
    if ($resultSize.Bottom -le $initialSize.Bottom) { throw "Window did not expand for the report." }
    Click $refresh
    Wait-Until { [Probe]::IsWindowEnabled($refresh) }
    Click $copy
    $report = Get-Clipboard -Raw
    foreach ($field in @('PC Specs Checker',$env:COMPUTERNAME,'Процессор:','Видеокарта:','Оперативная память:','Система:')) {
        if (!$report -or !$report.Contains($field)) { throw "Missing field: $field" }
    }
    if ($report -notmatch 'Логические процессоры: [1-9]' -or $report -notmatch 'Оперативная память: [1-9]') { throw 'Missing CPU or RAM reading.' }

    $dialog = SaveDialog
    [void][Probe]::PostMessageW($dialog,0x111,2,0) # IDCANCEL
    Wait-Until { [Probe]::IsWindowEnabled($window) }
    [void]$app.CloseMainWindow()
    if (!$app.WaitForExit(5000) -or $app.ExitCode -ne 0) { throw 'Application did not close normally.' }
} finally {
    if (!$app.HasExited) { $app.Kill() }
}
