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
# immediate children of the prevalidated application HWND.
function Send-ControlAction([string] $Id, [ValidateSet('Invoke','Toggle')] [string] $Action, [switch] $ExpectDisabled) {
    [uint32]$pidNow = 0
    if (![AutomationTypes]::GetWindowThreadProcessId([IntPtr]$target, [ref]$pidNow) -or
        $pidNow -ne $owner -or $focusSetting.GetValue($client) -ne 0) { throw 'Target or focus policy changed' }
    $condition = $client.CreatePropertyCondition($key.Id, $Id)
    $children = [UIAutomationClient.TreeScope]::TreeScope_Children
    $control = $elementType.GetMethod('FindFirst').Invoke($root, @($children, $condition))
    if (!$control -or $elementType.GetProperty('CurrentProcessId').GetValue($control) -ne $owner -or
        $elementType.GetProperty('CurrentAutomationId').GetValue($control) -cne $Id -or
        [bool]$elementType.GetProperty('CurrentIsEnabled').GetValue($control) -eq [bool]$ExpectDisabled) {
        throw "Invalid target for $Action"
    }
    $pattern = if ($Action -eq 'Invoke') {
        [Windows.Automation.InvokePattern]::Pattern.Id
    } else {
        [Windows.Automation.TogglePattern]::Pattern.Id
    }
    $provider = $elementType.GetMethod('GetCurrentPattern').Invoke($control, @($pattern))
    $interface = $automation.GetType("UIAutomationClient.IUIAutomation" + $Action + "Pattern")
    try {
        $null = $interface.GetMethod($Action).Invoke($provider, @())
    } catch {
        if (!$ExpectDisabled -or $_.Exception.GetBaseException().HResult -ne 0x80040200) { throw }
        Write-Output 'Toggle rejected with UIA_E_ELEMENTNOTENABLED'
        return
    }
    if ($ExpectDisabled) { throw 'Disabled control accepted an action' }
}

function Get-Layers {
    $all = $window.FindAll($scope, [Windows.Automation.Condition]::TrueCondition)
    if ($all.Count -ne (7 + [int]$hasEditor)) { throw "Unexpected number of children $($all.Count)" }
    foreach ($child in $all) {
        if ($child.Current.ProcessId -ne $owner -or $child.Current.HasKeyboardFocus) { throw 'Unexpected owner or focus' }
        if ($child.Current.Name -like 'Слой *') { $child }
    }
}

$apply = Get-Control 'ui:0000000000000001'
$grid = Get-Control 'ui:0000000000000002'
$snap = Get-Control 'ui:0000000000000003'
$print = Get-Control 'ui:0000000000000004'
$gridId = $grid.GetRuntimeId() -join ','
$first = @(Get-Layers)
if ($first.Count -ne 3 -or $first[0].Current.Name -cne 'Слой 0' -or
    $first[2].Current.Name -cne 'Слой 2') { throw 'Unexpected initial range or overscan' }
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
if ($last.Count -ne 3 -or $last[0].Current.Name -cne 'Слой 99997' -or
    $last[2].Current.Name -cne 'Слой 99999') { throw 'Wrong final list range' }
try {
    $null = $first[0].GetCurrentPropertyValue($key)
    throw 'Unmounted row still available'
} catch [Windows.Automation.ElementNotAvailableException] {}
Send-ControlAction $grid.Current.AutomationId Toggle
Wait-TextCondition { $check.Current.ToggleState -eq $on } 'Checkbox did not change'
if ($switch.Current.ToggleState -ne $off) { throw 'Changed the wrong switch' }
Send-ControlAction $snap.Current.AutomationId Toggle
Wait-TextCondition { $switch.Current.ToggleState -eq $on } 'Switch did not change'
if ($check.Current.ToggleState -ne $on -or $window.Current.HasKeyboardFocus -or
    ((Get-Control $grid.Current.AutomationId).GetRuntimeId() -join ',') -cne $gridId) { throw 'State, focus or RuntimeId changed' }
if ($hasEditor -and ($text.DocumentRange.GetText(-1) -cne $expected -or $value.Current.IsReadOnly -or
    $text.GetSelection()[0].GetText(-1) -cne '')) { throw 'Invoke modified the editor or its selection' }
Write-Output 'UI Automation verified Invoke, two Toggle actions, resize and 3 of 100000 rows'
