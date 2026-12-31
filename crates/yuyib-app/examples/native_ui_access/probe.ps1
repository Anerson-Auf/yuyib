trap {
    Write-Output ("Control probe at line " + $_.InvocationInfo.ScriptLineNumber + " " + $_.Exception.Message)
    exit 1
}
$key = [Windows.Automation.AutomationElement]::AutomationIdProperty
$scope = [Windows.Automation.TreeScope]::Children
$preview = [bool][int]$env:YUYIB_TEXT_PROBE_IME
$window = Get-TextWindow

function Get-Control([string] $Id) {
    $element = $window.FindFirst($scope, [Windows.Automation.PropertyCondition]::new($key, $Id))
    if (!$element -or $element.Current.ProcessId -ne $owner -or $element.Current.AutomationId -cne $Id) {
        throw "Unexpected control or process for $Id"
    }
    $element
}

# Use only the dedicated client with automatic focus disabled, and only
# direct children of the prevalidated HWND or its own named virtual list.
function Get-ProbeElement([string] $Id, [switch] $Row) {
    [uint32]$pidNow = 0
    if (![AutomationTypes]::GetWindowThreadProcessId([IntPtr]$target, [ref]$pidNow) -or
        $pidNow -ne $owner -or $focusSetting.GetValue($client) -ne 0) { throw 'Target or focus policy changed' }
    $condition = $client.CreatePropertyCondition($key.Id, $Id)
    $children = [UIAutomationClient.TreeScope]::TreeScope_Children
    $parent = if ($Row) { Get-ProbeElement 'ui:0000000000000005' } else { $root }
    $control = $elementType.GetMethod('FindFirst').Invoke($parent, @($children, $condition))
    if (!$control -or $elementType.GetProperty('CurrentProcessId').GetValue($control) -ne $owner -or
        $elementType.GetProperty('CurrentAutomationId').GetValue($control) -cne $Id) {
        throw "Unexpected target $Id"
    }
    $control
}

function Send-ControlAction([string] $Id, [ValidateSet('Invoke','Toggle')] [string] $Action, [switch] $ExpectDisabled, [switch] $Row) {
    $control = Get-ProbeElement $Id -Row:$Row
    if ([bool]$elementType.GetProperty('CurrentIsEnabled').GetValue($control) -eq [bool]$ExpectDisabled) {
        throw "Invalid target for $Action"
    }
    $pattern = if ($Action -eq 'Invoke') {
        [Windows.Automation.InvokePattern]::Pattern.Id
    } else {
        [Windows.Automation.TogglePattern]::Pattern.Id
    }
    $provider = $elementType.GetMethod('GetCurrentPattern').Invoke($control, @($pattern))
    # AccessKit omits Invoke when the disabled button has no Click action.
    # A checkbox can still expose its read-only Toggle state.
    if ($null -eq $provider) {
        if (!$ExpectDisabled -or $Action -ne 'Invoke') { throw "Missing $Action pattern" }
        Write-Output 'Disabled button does not expose Invoke'
        return
    }
    $interface = $automation.GetType("UIAutomationClient.IUIAutomation" + $Action + "Pattern")
    try {
        $null = $interface.GetMethod($Action).Invoke($provider, @())
    } catch {
        if (!$ExpectDisabled -or $_.Exception.GetBaseException().HResult -ne 0x80040200) { throw }
        Write-Output "$Action rejected with UIA_E_ELEMENTNOTENABLED"
        return
    }
    if ($ExpectDisabled) { throw 'Disabled control accepted an action' }
}

function Get-Layers {
    $all = $list.FindAll($scope, [Windows.Automation.Condition]::TrueCondition)
    foreach ($child in $all) {
        if ($child.Current.ProcessId -ne $owner -or $child.Current.HasKeyboardFocus) { throw 'Unexpected owner or focus' }
        if ($child.Current.Name -notlike 'Слой *') { throw 'Unexpected list child' }
        $child
    }
}

function Assert-Position($Item, [int] $Position, [int] $Count) {
    $node = Get-ProbeElement $Item.Current.AutomationId -Row
    $read = $elementType.GetMethod('GetCurrentPropertyValue')
    # UIA_PositionInSetPropertyId and UIA_SizeOfSetPropertyId use one-based positions.
    $index = $read.Invoke($node, @(30152))
    $size = $read.Invoke($node, @(30153))
    if ($index -ne $Position -or $size -ne $Count) {
        throw "Expected $Position of $Count, received $index of $size"
    }
}

$top = $window.FindAll($scope, [Windows.Automation.Condition]::TrueCondition)
if ($top.Count -ne (5 + [int]$hasEditor)) { throw "Unexpected root child count $($top.Count)" }
$list = Get-Control 'ui:0000000000000005'
if ($list.Current.ControlType -ne [Windows.Automation.ControlType]::List -or $list.Current.Name -cne 'Слои') {
    throw 'Missing accessible list'
}
$listId = $list.GetRuntimeId() -join ','
$apply = Get-Control 'ui:0000000000000001'
$grid = Get-Control 'ui:0000000000000002'
$snap = Get-Control 'ui:0000000000000003'
$print = Get-Control 'ui:0000000000000004'
$gridId = $grid.GetRuntimeId() -join ','
$first = @(Get-Layers)
if ($first.Count -ne 3 -or $first[0].Current.Name -cne 'Слой 0' -or
    $first[2].Current.Name -cne 'Слой 2') { throw 'Unexpected initial range or overscan' }
Assert-Position $first[0] 1 100000
Assert-Position $first[2] 3 100000
if ($apply.Current.Name -cne 'Применить' -or $grid.Current.Name -cne 'Сетка' -or
    $snap.Current.Name -cne 'Привязка' -or $print.Current.Name -cne 'Печать') { throw 'Unexpected labels' }
$button = [Windows.Automation.ControlType]::Button
if ($apply.Current.ControlType -ne $button -or $snap.Current.ControlType -ne $button -or
    $grid.Current.ControlType -ne [Windows.Automation.ControlType]::CheckBox) { throw 'Unexpected control types' }
if ($window.Current.HasKeyboardFocus -or $print.Current.IsEnabled -or
    $apply.Current.IsEnabled -eq $preview -or $grid.Current.IsEnabled -eq $preview -or
    $snap.Current.IsEnabled -eq $preview) { throw 'Unexpected input state' }
$bounds = $apply.Current.BoundingRectangle
if ([Math]::Abs($bounds.Width - [int]$env:YUYIB_TEXT_PROBE_WIDTH) -gt 1 -or
    [Math]::Abs($bounds.Height - [int]$env:YUYIB_TEXT_PROBE_HEIGHT) -gt 1 -or
    $bounds.Bottom -gt $grid.Current.BoundingRectangle.Top) { throw 'Wrong control bounds' }

if ($hasEditor) {
    $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Название')
    $editor = $window.FindFirst($scope, $condition)
    if (!$editor -or $editor.Current.ProcessId -ne $owner) { throw 'Editor missing' }
    $text = $editor.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern)
    $value = $editor.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    $expected = "е$([char]0x301)🚀"
    if ($preview) { $expected += '東京' }
    if ($text.DocumentRange.GetText(-1) -cne $expected) { throw 'Unexpected editor value' }
}
if ($preview) {
    Send-ControlAction $grid.Current.AutomationId Toggle -ExpectDisabled
    Send-ControlAction $first[0].Current.AutomationId Invoke -ExpectDisabled -Row
    if ($text.GetSelection()[0].GetText(-1) -cne '東京' -or $first[0].Current.IsEnabled) {
        throw 'Preedit or control isolation failed'
    }
    Write-Output 'UI Automation verified IME selection and disabled controls'
    return
}

$off = [Windows.Automation.ToggleState]::Off
$on = [Windows.Automation.ToggleState]::On
$check = $grid.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
$switch = $snap.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
if ($check.Current.ToggleState -ne $off -or $switch.Current.ToggleState -ne $off) { throw 'Wrong initial value' }
Send-ControlAction $apply.Current.AutomationId Invoke
$width = [int]$env:YUYIB_TEXT_PROBE_RESIZED
Wait-TextCondition {
    $apply.Current.Name -ceq 'Готово' -and [Math]::Abs($apply.Current.BoundingRectangle.Width - $width) -le 1
} 'Invoke or resize failed'
$last = @(Get-Layers)
if ($last.Count -ne 2 -or $last[0].Current.Name -cne 'Слой 99997' -or
    $last[1].Current.Name -cne 'Слой 99998') { throw 'Resize lost the first visible record' }
Assert-Position $last[1] 99999 100000
$retained = $last[1].GetRuntimeId() -join ','
try {
    $null = $first[0].GetCurrentPropertyValue($key)
    throw 'Unmounted row still available'
} catch [Windows.Automation.ElementNotAvailableException] {}
Send-ControlAction $grid.Current.AutomationId Toggle
Wait-TextCondition { $check.Current.ToggleState -eq $on } 'Checkbox did not change'
$filtered = @(Get-Layers)
if ($filtered.Count -ne 2 -or $filtered[0].Current.Name -cne 'Слой 99996' -or
    ($filtered[1].GetRuntimeId() -join ',') -cne $retained) { throw 'Filter lost a surviving key' }
Assert-Position $filtered[1] 50000 50000
if ($switch.Current.ToggleState -ne $off) { throw 'Changed the wrong switch' }
Send-ControlAction $snap.Current.AutomationId Toggle
Wait-TextCondition { $switch.Current.ToggleState -eq $on } 'Switch did not change'
$reversed = @(Get-Layers)
if ($reversed.Count -ne 2 -or $reversed[1].Current.Name -cne 'Слой 99994' -or
    ($list.GetRuntimeId() -join ',') -cne $listId) { throw 'Reorder lost the anchor or list identity' }
Assert-Position $reversed[1] 3 50000
Send-ControlAction $reversed[1].Current.AutomationId Invoke -Row
Wait-TextCondition { $reversed[1].Current.Name -ceq 'Слой 99994 выбран' } 'Wrong row action after reorder'
if ($check.Current.ToggleState -ne $on -or $window.Current.HasKeyboardFocus -or
    ((Get-Control $grid.Current.AutomationId).GetRuntimeId() -join ',') -cne $gridId) { throw 'State, focus or RuntimeId changed' }
if ($hasEditor -and ($text.DocumentRange.GetText(-1) -cne $expected -or $value.Current.IsReadOnly -or
    $text.GetSelection()[0].GetText(-1) -cne '')) { throw 'Invoke modified the editor or its selection' }
Write-Output 'UI Automation verified resize, filtering, order, stable IDs and Invoke at position 3 of 50000'
