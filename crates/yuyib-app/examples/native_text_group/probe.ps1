trap {
    Write-Output ("UI Automation client failure at line " + $_.InvocationInfo.ScriptLineNumber + " " + $_.Exception.Message)
    exit 1
}
$key = [Windows.Automation.AutomationElement]::AutomationIdProperty
$nameProvider = Get-TextValueProvider $key 'layer.name'
$noteProvider = Get-TextValueProvider $key 'layer.note'
$window = Get-TextWindow

function Get-LayerField([string] $Id) {
    $condition = [Windows.Automation.PropertyCondition]::new($key, $Id)
    $field = $window.FindFirst([Windows.Automation.TreeScope]::Children, $condition)
    if ($field -and ($field.Current.ProcessId -ne $owner -or $field.Current.AutomationId -cne $Id)) {
        throw 'Unexpected layer field owner or ID'
    }
    $field
}

$name = Get-LayerField 'layer.name'
$note = Get-LayerField 'layer.note'
$locked = Get-LayerField 'layer.locked'
if (!$name -or !$note -or !$locked -or (Get-LayerField 'layer.hidden')) { throw 'Incorrect visible fields' }
if ($locked.Current.IsEnabled -or !$name.Current.IsEnabled -or !$note.Current.IsEnabled) { throw 'Incorrect enabled state' }
if ($name.Current.Name -cne 'Слой' -or $note.Current.Name -cne 'Слой') { throw 'Unstable labels' }
if ($window.Current.HasKeyboardFocus -or $name.Current.HasKeyboardFocus -or $note.Current.HasKeyboardFocus) {
    throw 'Unexpected keyboard focus'
}
$runtimeId = $note.GetRuntimeId() -join ','
$removedId = $locked.GetRuntimeId() -join ','
$bounds = $name.Current.BoundingRectangle
if ([Math]::Abs($bounds.Width - [int]$env:YUYIB_TEXT_PROBE_WIDTH) -gt 1 -or
    [Math]::Abs($bounds.Height - [int]$env:YUYIB_TEXT_PROBE_HEIGHT) -gt 1 -or
    $bounds.Bottom -ge $note.Current.BoundingRectangle.Top) { throw 'Incorrect field geometry' }
$nameText = $name.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern)
$noteText = $note.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern)
$nameValue = $name.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
$noteValue = $note.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
$preview = [int]$env:YUYIB_TEXT_PROBE_IME
$expected = "е$([char]0x301)🚀"
if ($preview) { $expected += '東京' }
if ($nameText.DocumentRange.GetText(-1) -cne $expected -or $noteText.DocumentRange.GetText(-1) -cne 'אב') {
    throw 'Incorrect initial text'
}
if (!$noteValue.Current.IsReadOnly -or $nameValue.Current.IsReadOnly -ne [bool]$preview) {
    throw 'Unexpected initial editing owner'
}

# The host resizes only after rejecting a request on an inactive field
# or a request that would overwrite the IME selection.
if ($preview) { $nameText.DocumentRange.Select() } else { $noteText.DocumentRange.Select() }
$width = [int]$env:YUYIB_TEXT_PROBE_RESIZED
Wait-TextCondition { [Math]::Abs($name.Current.BoundingRectangle.Width - $width) -le 1 } 'Expected rejection and resize'
if ([Math]::Abs($note.Current.BoundingRectangle.Width - $width) -gt 1 -or
    $noteValue.Current.Value -cne 'אב' -or $nameValue.Current.Value -cne $expected) { throw 'Resize changed another field' }
if ($preview) {
    if (!$nameValue.Current.IsReadOnly -or $nameText.GetSelection()[0].GetText(-1) -cne '東京') {
        throw 'IME selection changed'
    }
    return
}

$start = [Windows.Automation.Text.TextPatternRangeEndpoint]::Start
$end = [Windows.Automation.Text.TextPatternRangeEndpoint]::End
$unit = [Windows.Automation.Text.TextUnit]::Character
$range = $nameText.DocumentRange
$range.MoveEndpointByRange($end, $range, $start)
if ($range.MoveEndpointByUnit($end, $unit, 1) -ne 1) { throw 'Missing first grapheme' }
$range.Select()
Wait-TextCondition { $nameText.GetSelection()[0].GetText(-1) -ceq "е$([char]0x301)" } 'Incorrect name selection'
$box = $nameText.GetSelection()[0].GetBoundingRectangles()[0]
if (!$name.Current.BoundingRectangle.Contains($box) -or $box.Width -le 0) { throw 'Selection escaped name field' }
$set.Invoke($nameProvider, @('Туман'))
Wait-TextCondition { $nameValue.Current.Value -ceq 'Туман' -and !$noteValue.Current.IsReadOnly } 'Session did not switch'
if (!$nameValue.Current.IsReadOnly -or (Get-LayerField 'layer.locked')) { throw 'Stale group membership' }
if (((Get-LayerField 'layer.note').GetRuntimeId() -join ',') -cne $runtimeId) { throw 'Note identity changed' }
$noteText.DocumentRange.Select()
Wait-TextCondition { $noteText.GetSelection()[0].GetText(-1) -ceq 'אב' } 'Incorrect RTL selection'
$box = $noteText.GetSelection()[0].GetBoundingRectangles()[0]
if (!$note.Current.BoundingRectangle.Contains($box) -or $box.Width -le 0) { throw 'Selection escaped note field' }
$set.Invoke($noteProvider, @('東京🚀'))
Wait-TextCondition { $noteValue.Current.Value -ceq '東京🚀' -and !(Get-LayerField 'layer.name') } 'Incorrect final tree'
if (((Get-LayerField 'layer.note').GetRuntimeId() -join ',') -cne $runtimeId) { throw 'Note identity changed' }
$replacement = Get-LayerField 'layer.locked'
if (!$replacement -or $replacement.Current.IsEnabled -or ($replacement.GetRuntimeId() -join ',') -ceq $removedId) {
    throw 'Reinserted field has an incorrect identity or enabled state'
}
$retired = 0
foreach ($old in @($name, $locked)) {
    try {
        $null = $old.GetCurrentPropertyValue($key)
    } catch [Windows.Automation.ElementNotAvailableException] {
        $retired++
    }
}
if ($retired -ne 2) { throw 'A retired element still resolves' }
if ($window.Current.HasKeyboardFocus -or $note.Current.HasKeyboardFocus) { throw 'Unexpected keyboard focus' }
Write-Output 'UI Automation verified replacement identity and two unavailable elements'
