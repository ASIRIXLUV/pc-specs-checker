param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class Probe {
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
function Click([IntPtr]$Control) {
    [void][Probe]::SendMessageW($Control, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero)
}
function Rows { [Probe]::SendMessageW($list,0x18B,[IntPtr]::Zero,[IntPtr]::Zero).ToInt32() }
function SaveDialog {
    [void][Probe]::PostMessageW($window,0x111,104,0)
    Wait-Until { [Probe]::FindWindowW('#32770','Сохранить отчёт') -ne [IntPtr]::Zero }
    $handle = [Probe]::FindWindowW('#32770','Сохранить отчёт')

    return $handle
}
$app = Start-Process -FilePath $Executable -PassThru
$file = Join-Path $env:TEMP ("PC-Specs-Проверка-" + [guid]::NewGuid() + ".txt")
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
    Click $start
    Wait-Until { [Probe]::IsWindowVisible($list) -and (Rows) -ge 6 }
    if ([Probe]::IsWindowVisible($start) -or ![Probe]::IsWindowVisible($save)) { throw 'Incorrect results screen.' }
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
    $dialog = SaveDialog
    $root = [Windows.Automation.AutomationElement]::FromHandle($dialog)
    $scope = [Windows.Automation.TreeScope]::Descendants
    $any = [Windows.Automation.Condition]::TrueCondition
    $valuePattern = [Windows.Automation.ValuePattern]::Pattern
    function Get-FileNameField {
        foreach ($item in $root.FindAll($scope, $any)) {
            $pattern = $null
            if ($item.TryGetCurrentPattern($valuePattern, [ref]$pattern) -and !$pattern.Current.IsReadOnly -and $pattern.Current.Value -like 'PC-Specs-*') {
                return $pattern
            }
        }
    }
    Wait-Until { $null -ne (Get-FileNameField) }
    (Get-FileNameField).SetValue($file)
    $button = $root.FindFirst($scope, [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::AutomationIdProperty, '1'))
    if (!$button) { throw 'Save button missing.' }
    $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    Wait-Until { Test-Path -LiteralPath $file }
    if ([IO.File]::ReadAllText($file) -cne $report) { throw 'Export differs from the clipboard report.' }
    [void]$app.CloseMainWindow()
    if (!$app.WaitForExit(5000) -or $app.ExitCode -ne 0) { throw 'Application did not close normally.' }
} catch {
    if ($root) {
        foreach ($n in $root.FindAll($scope, $any)) {
            $v = $null
            $value = if ($n.TryGetCurrentPattern($valuePattern,[ref]$v)) { $v.Current.Value }
            Write-Host "$($n.Current.ControlType.ProgrammaticName) id=$($n.Current.AutomationId) name=$($n.Current.Name) value=$value"
        }
    }
    throw
} finally {
    if (!$app.HasExited) { $app.Kill() }
    if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
}
