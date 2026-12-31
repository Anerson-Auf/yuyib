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
# A filter replaces the visible rows. Reading Current on a previous row
# after FindAll can return a missing process id even in the same window.
$cache = [Windows.Automation.CacheRequest]::new()
$cache.TreeScope = [Windows.Automation.TreeScope]::Element -bor $scope
$cache.Add([Windows.Automation.AutomationElement]::NameProperty)
$cache.Add([Windows.Automation.AutomationElement]::ProcessIdProperty)
$cache.Add([Windows.Automation.AutomationElement]::HasKeyboardFocusProperty)

function Get-Rows {
    $cache.Push()
    try { $list = $window.FindFirst($scope, $layerSelector) }
    finally { $cache.Pop() }
    if (!$list) { return }
    if ($list.Cached.ProcessId -ne $owner -or $list.Cached.Name -cne 'Слои') { throw 'Wrong list' }
    foreach ($row in $list.CachedChildren) {
        if ($row.Cached.ProcessId -ne $owner) { throw 'Unexpected row process' }
        if ($row.Cached.HasKeyboardFocus) { throw 'Row took keyboard focus' }
        $row.Cached.Name
    }
}
function Set-Query([string] $Value) {
    $null = Get-TextWindow
    if ($focusSetting.GetValue($client) -ne 0) { throw 'Client focus policy changed' }
    $null = $set.Invoke($pattern, @($Value))
    $current = $automation.GetType('UIAutomationClient.IUIAutomationValuePattern').GetProperty('CurrentValue')
    Wait-TextCondition { $current.GetValue($pattern) -ceq $Value } 'Query did not reach the provider'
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
