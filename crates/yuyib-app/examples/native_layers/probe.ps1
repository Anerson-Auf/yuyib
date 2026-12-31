trap {
    Write-Output ("Layer probe at line " + $_.InvocationInfo.ScriptLineNumber + " " + $_.Exception.Message)
    exit 1
}
$key = [Windows.Automation.AutomationElement]::AutomationIdProperty
$pattern = Get-TextValueProvider $key 'search'
$window = Get-TextWindow
$scope = [Windows.Automation.TreeScope]::Children
$listId = 'ui:0000000000000005'
$layerSelector = [Windows.Automation.PropertyCondition]::new($key, $listId)
function Get-Rows {
    $list = $window.FindFirst($scope, $layerSelector)
    if (!$list) { return }
    if ($list.Current.ProcessId -ne $owner -or $list.Current.Name -cne 'Слои') { throw 'Wrong list' }
    $rows = $list.FindAll($scope, [Windows.Automation.Condition]::TrueCondition)
    foreach ($row in $rows) {
        if ($row.Current.ProcessId -ne $owner -or $row.Current.HasKeyboardFocus) { throw 'Unexpected focus or process' }
        $row.Current.Name
    }
}
function Set-Query([string] $Value) {
    $null = Get-TextWindow
    if ($focusSetting.GetValue($client) -ne 0) { throw 'Client focus policy changed' }
    $null = $set.Invoke($pattern, @($Value))
}

Wait-TextCondition { @(Get-Rows).Count -gt 3 } 'Expected visible rows'
Set-Query 'ФОНАРИ'
Wait-TextCondition {
    $rows = @(Get-Rows)
    $rows.Count -gt 2 -and @($rows | Where-Object { $_ -notlike '*Фонари*' }).Count -eq 0
} 'Case-insensitive filter did not reach the provider'
Set-Query '91857'
Wait-TextCondition {
    $rows = @(Get-Rows)
    $rows.Count -eq 1 -and $rows[0] -like '*091857*'
} 'Numeric lookup did not expose one row'
Set-Query 'нет такой записи'
Wait-TextCondition { @(Get-Rows).Count -eq 0 } 'Stale rows in empty state'
Set-Query ''
Wait-TextCondition {
    $rows = @(Get-Rows)
    $rows.Count -gt 3 -and $rows[0] -like '*000001*'
} 'Clearing the field did not restore the full list'
Write-Output 'Verified live Cyrillic search, numeric lookup, empty results and recovery'
