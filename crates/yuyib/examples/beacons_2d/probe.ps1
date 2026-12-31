trap {
    Write-Output ("Island probe at line " + $_.InvocationInfo.ScriptLineNumber + " " + $_.Exception.Message)
    exit 1
}
$key = [Windows.Automation.AutomationElement]::AutomationIdProperty
$scope = [Windows.Automation.TreeScope]::Children
$window = Get-TextWindow
$islandRangeType = $automation.GetType('UIAutomationClient.IUIAutomationRangeValuePattern')
$islandToggleType = $automation.GetType('UIAutomationClient.IUIAutomationTogglePattern')

function Get-IslandControl([int]$Number) {
    $id = 'ui:' + $Number.ToString('x16')
    $node = $window.FindFirst($scope, [Windows.Automation.PropertyCondition]::new($key, $id))
    if (!$node) { return }
    if ($node.Current.ProcessId -ne $owner -or $node.Current.AutomationId -cne $id -or
        $node.Current.HasKeyboardFocus) { throw "Unexpected island control $id" }
    $node
}

function Get-IslandFocusId {
    # Inspect only this HWND and its controls. An inactive window normally has no focus.
    $focused = [Windows.Automation.AutomationElement]::HasKeyboardFocusProperty
    $local = [Windows.Automation.TreeScope]::Element -bor $scope
    $node = $window.FindFirst($local, [Windows.Automation.PropertyCondition]::new($focused, $true))
    if (!$node) { return }
    if ($node.Current.ProcessId -ne $owner) { throw 'Unexpected focus owner' }
    $node.GetRuntimeId() -join ','
}

function Assert-IslandName([int]$Number, [string]$Expected) {
    Wait-TextCondition {
        $node = Get-IslandControl $Number
        $node -and $node.Current.Name.Contains($Expected)
    } "Expected control $Number to contain $Expected"
}

function Get-IslandPattern([int]$Number, [int]$PatternId) {
    [uint32]$currentOwner = 0
    if (![AutomationTypes]::GetWindowThreadProcessId([IntPtr]$target, [ref]$currentOwner) -or
        $currentOwner -ne $owner -or $focusSetting.GetValue($client) -ne 0) { throw 'Target or focus policy changed' }
    $id = 'ui:' + $Number.ToString('x16')
    $condition = $client.CreatePropertyCondition($key.Id, $id)
    $children = [UIAutomationClient.TreeScope]::TreeScope_Children
    $node = $elementType.GetMethod('FindFirst').Invoke($root, @($children, $condition))
    if (!$node -or $elementType.GetProperty('CurrentProcessId').GetValue($node) -ne $owner -or
        $elementType.GetProperty('CurrentAutomationId').GetValue($node) -cne $id -or
        !$elementType.GetProperty('CurrentIsEnabled').GetValue($node)) { throw "Invalid target $id" }
    $provider = $elementType.GetMethod('GetCurrentPattern').Invoke($node, @($PatternId))
    if (!$provider) { throw "Missing pattern $PatternId for $id" }
    $provider
}

function Invoke-IslandControl([int]$Number) {
    $provider = Get-IslandPattern $Number ([Windows.Automation.InvokePattern]::Pattern.Id)
    $null = $automation.GetType('UIAutomationClient.IUIAutomationInvokePattern').GetMethod('Invoke').Invoke($provider, @())
}

function Start-IslandWaypoint {
    Assert-IslandName 41 'Добавить точку маршрута'
    Invoke-IslandControl 41
    Assert-IslandName 41 'Отменить выбор точки маршрута'
}

function Assert-IslandItinerary([switch]$Paused) {
    if ($Paused) {
        Wait-TextCondition {
            $null -eq (Get-IslandControl 41) -and $null -eq (Get-IslandControl 42)
        } 'Route editing controls still present on pause'
    } else {
        Assert-IslandName 41 'Добавить точку маршрута'
    }
    Assert-IslandName 6 'В пути 2 из 4'
    Assert-IslandName 21 'Точка 1'
    Assert-IslandName 22 'Текущая цель'
}

function Undo-IslandWaypoint {
    Assert-IslandName 42 'Убрать последнюю точку маршрута'
    Invoke-IslandControl 42
    Assert-IslandName 21 'Текущая цель'
    Assert-IslandName 6 'Цель — Лисья бухта'
}

function Get-IslandTimeRange {
    $range = Get-IslandPattern 37 ([Windows.Automation.RangeValuePattern]::Pattern.Id)
    if ($islandRangeType.GetProperty('CurrentIsReadOnly').GetValue($range) -or
        $islandRangeType.GetProperty('CurrentMinimum').GetValue($range) -ne 0 -or
        $islandRangeType.GetProperty('CurrentMaximum').GetValue($range) -ne 96 -or
        $islandRangeType.GetProperty('CurrentSmallChange').GetValue($range) -ne 1 -or
        $islandRangeType.GetProperty('CurrentLargeChange').GetValue($range) -ne 10) {
        throw 'Expected a writable time slider from 0 to 96 with changes of 1 and 10'
    }
    $range
}

function Assert-IslandTime([int]$ClockValue, [string]$ClockLabel) {
    Wait-TextCondition {
        $node = Get-IslandControl 37
        if (!$node -or !$node.Current.Name.Contains("Время суток, $ClockLabel")) { return $false }
        if ($node.Current.ControlType -ne [Windows.Automation.ControlType]::Slider) {
            throw 'Expected a time slider on control 37'
        }
        $range = Get-IslandTimeRange
        $islandRangeType.GetProperty('CurrentValue').GetValue($range) -eq $ClockValue
    } "Expected time slider 37 to show $ClockLabel with value $ClockValue"
}

function Assert-IslandTimeMode([Windows.Automation.ToggleState]$ExpectedState) {
    Wait-TextCondition {
        $node = Get-IslandControl 38
        if (!$node -or !$node.Current.Name.Contains('Смена времени в пути')) { return $false }
        $provider = Get-IslandPattern 38 ([Windows.Automation.TogglePattern]::Pattern.Id)
        $state = $islandToggleType.GetProperty('CurrentToggleState').GetValue($provider)
        $null -ne $state -and [int]$state -eq [int]$ExpectedState
    } "Expected time toggle 38 to be $ExpectedState"
}

function Invoke-IslandTimeToggle {
    $provider = Get-IslandPattern 38 ([Windows.Automation.TogglePattern]::Pattern.Id)
    $null = $islandToggleType.GetMethod('Toggle').Invoke($provider, @())
}

Assert-IslandName 6 'Зажгите три маяка'
$status = Get-IslandControl 6
if ($status.Current.ControlType -ne [Windows.Automation.ControlType]::StatusBar -or
    $status.Current.IsKeyboardFocusable -or
    $status.GetCurrentPropertyValue([Windows.Automation.AutomationElement]::IsInvokePatternAvailableProperty)) {
    throw 'The status must be passive'
}
Assert-IslandName 10 'Столбец 16, строка 15'
$chart = Get-IslandControl 10
if ($chart.Current.ControlType -ne [Windows.Automation.ControlType]::Button) { throw 'Missing chart action' }
Invoke-IslandControl 10
Assert-IslandName 6 'Вы уже здесь'
Assert-IslandName 21 'Лисья бухта. Идти к маяку'
Invoke-IslandControl 21
Assert-IslandName 21 'Текущая цель'
Assert-IslandName 6 'Цель — Лисья бухта'
Assert-IslandName 10 'Столбец 34, строка 8'
if (!$chart.Current.Name.Contains('Лисья бухта') -or !$status.Current.Name.Contains('Лисья бухта')) {
    throw 'The chart or status lost its original registration'
}
Start-IslandWaypoint
Invoke-IslandControl 22
Assert-IslandItinerary
# Wait for both changes of the same button before checking the untouched trip.
Start-IslandWaypoint
Invoke-IslandControl 41
Assert-IslandItinerary
Undo-IslandWaypoint
Start-IslandWaypoint
Invoke-IslandControl 22
Assert-IslandItinerary
Invoke-IslandControl 33
Assert-IslandName 33 'Опустить мост'
Invoke-IslandControl 30
Assert-IslandName 30 'Продолжить'
Assert-IslandItinerary -Paused
Assert-IslandName 34 'Сохранить'
Assert-IslandTime 48 '12:00'
Assert-IslandTimeMode Off
# Repeating the current value must leave this provider ready for the next change.
$previousFocus = Get-IslandFocusId
$islandRange = Get-IslandTimeRange
$setIslandTime = $islandRangeType.GetMethod('SetValue')
$null = $setIslandTime.Invoke($islandRange, @([double]48))
if ($islandRangeType.GetProperty('CurrentValue').GetValue($islandRange) -ne 48) {
    throw 'Setting noon again changed the time'
}
$null = $setIslandTime.Invoke($islandRange, @([double]49))
Assert-IslandTime 49 '12:15'
if ($previousFocus -cne (Get-IslandFocusId)) { throw 'Setting the time changed keyboard focus' }
Invoke-IslandControl 34
Assert-IslandName 6 'Сохранено в памяти'
Invoke-IslandControl 30
Assert-IslandName 30 'Пауза'
Wait-TextCondition { $null -eq (Get-IslandControl 37) } 'Time slider still present after resume'
Wait-TextCondition { $null -eq (Get-IslandControl 38) } 'Time toggle still present after resume'
# Change the live route so only restoring the checkpoint can bring back point two.
Undo-IslandWaypoint
Invoke-IslandControl 33
Assert-IslandName 33 'Поднять мост'
Invoke-IslandControl 30
Assert-IslandName 35 'Загрузить'
Assert-IslandTime 49 '12:15'
Assert-IslandTimeMode Off
$islandRange = Get-IslandTimeRange
$null = $setIslandTime.Invoke($islandRange, @([double]84))
Assert-IslandTime 84 '21:00'
Invoke-IslandTimeToggle
Assert-IslandTimeMode On
Assert-IslandTime 84 '21:00'
Invoke-IslandControl 35
Assert-IslandName 6 'Игра загружена'
Assert-IslandName 33 'Опустить мост'
Assert-IslandName 30 'Продолжить'
Assert-IslandItinerary -Paused
Assert-IslandTimeMode On
Assert-IslandTime 84 '21:00'
Invoke-IslandTimeToggle
Assert-IslandTimeMode Off
Assert-IslandTime 84 '21:00'
Write-Output 'Verified chart activation, persistent UIA nodes, status, route, bridge, pause and checkpoint'
Write-Output 'Verified RangeValue 48 -> 48 -> 49, focus, 12:15 after resume and pause, Toggle Off -> On -> Off'
Write-Output 'Verified UIA waypoint selection, cancellation, undo and two-point route restoration on load'
