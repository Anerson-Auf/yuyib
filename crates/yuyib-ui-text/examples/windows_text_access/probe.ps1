$pattern = Get-TextValueProvider ([Windows.Automation.AutomationElement]::NameProperty) 'Note'
$window = Get-TextWindow
$field = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Note')
$note = $window.FindFirst([Windows.Automation.TreeScope]::Children, $field)
if (!$note -or $note.Current.ProcessId -ne $owner) { throw 'Editable field unavailable' }
if ($window.Current.HasKeyboardFocus -or $note.Current.HasKeyboardFocus) { throw 'Unexpected keyboard focus' }
$bounds = $note.Current.BoundingRectangle
if ([Math]::Abs($bounds.Width - [int]$env:YUYIB_TEXT_PROBE_WIDTH) -gt 1 -or
    [Math]::Abs($bounds.Height - [int]$env:YUYIB_TEXT_PROBE_HEIGHT) -gt 1) { throw 'Incorrect physical field size' }
$text = $note.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern)
$value = $note.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
$expected = "A🚀е$([char]0x301)漢`nאב"
$preview = [int]$env:YUYIB_TEXT_PROBE_IME
if ($preview) { $expected += '東京' }
if ($text.DocumentRange.GetText(-1) -cne $expected) { throw 'Unexpected document text' }
if ($value.Current.Value -cne $expected) { throw 'Unexpected field value' }
if ($value.Current.IsReadOnly -ne [bool]$preview) { throw 'Incorrect IME read-only state' }

$start = [Windows.Automation.Text.TextPatternRangeEndpoint]::Start
$end = [Windows.Automation.Text.TextPatternRangeEndpoint]::End
$unit = [Windows.Automation.Text.TextUnit]::Character
$range = $text.DocumentRange
$range.MoveEndpointByRange($end, $range, $start)
if ($range.Move($unit, 1) -ne 1) { throw 'Unable to move caret' }
$resized = [int]$env:YUYIB_TEXT_PROBE_RESIZED
if ($preview) {
    if ($text.GetSelection()[0].GetText(-1) -cne '東京') { throw 'Missing IME selection' }
    $range.Select()
    # The host resizes only after rejecting the selection change.
    Wait-TextCondition { [Math]::Abs($note.Current.BoundingRectangle.Width - $resized) -le 1 } 'IME action not refused'
    if (!$value.Current.IsReadOnly -or $value.Current.Value -cne $expected -or
        $text.GetSelection()[0].GetText(-1) -cne '東京') { throw 'IME selection changed' }
    if ($window.Current.HasKeyboardFocus -or $note.Current.HasKeyboardFocus) { throw 'Keyboard focus changed' }
    return
}
$range.Select()
Wait-TextCondition { $text.GetSelection()[0].Compare($range) } 'Unexpected caret position'
if ($resized) {
    Wait-TextCondition { [Math]::Abs($note.Current.BoundingRectangle.Width - $resized) -le 1 } 'Resize did not update UIA'
    $bounds = $note.Current.BoundingRectangle
    if (!$text.GetSelection()[0].Compare($range)) { throw 'Resize moved the caret' }
}

if ($range.MoveEndpointByUnit($end, $unit, 2) -ne 2) { throw 'Unable to select two graphemes' }
$range.Select()
Wait-TextCondition { $text.GetSelection()[0].GetText(-1) -ceq "🚀е$([char]0x301)" } 'Unexpected selection'
$rects = $text.GetSelection()[0].GetBoundingRectangles()
if (!$rects.Length) { throw 'Selection has no bounds' }
foreach ($rect in $rects) {
    if (!$bounds.Contains($rect) -or $rect.Width -le 0 -or $rect.Height -le 0) {
        throw 'Selection falls outside the field'
    }
}
$first = $range.Clone()
if ($first.MoveEndpointByUnit($end, $unit, -1) -ne -1) { throw 'Unable to isolate the first grapheme' }
$box = $first.GetBoundingRectangles()[0]
$point = [Windows.Point]::new($box.Left + $box.Width / 3, $box.Top + $box.Height / 2)
$hit = $text.RangeFromPoint($point)
$hit.ExpandToEnclosingUnit($unit)
if ($hit.GetText(-1) -cne '🚀') { throw "Incorrect hit in the first selected grapheme at $point" }

$rtl = $text.DocumentRange
$rtl.MoveEndpointByRange($start, $rtl, $end)
if ($rtl.MoveEndpointByUnit($start, $unit, -2) -ne -2) { throw 'Unable to select RTL text' }
$rtl.Select()
Wait-TextCondition { $text.GetSelection()[0].GetText(-1) -ceq 'אב' } 'Unexpected RTL selection'
if ($text.GetSelection()[0].GetBoundingRectangles()[0].Top -le $box.Top) {
    throw 'RTL selection should be below the first line'
}

$set.Invoke($pattern, @(''))
Wait-TextCondition { $text.DocumentRange.GetText(-1) -ceq '' } 'Unable to clear the field'
if ($resized) {
    # The Application example sets a 64-byte editor limit and checks the refusal.
    $set.Invoke($pattern, @(('x' * 65)))
}
$set.Invoke($pattern, @('新しい値'))
Wait-TextCondition { $text.DocumentRange.GetText(-1) -ceq '新しい値' } 'ValuePattern.SetValue failed'
if ($window.Current.HasKeyboardFocus -or $note.Current.HasKeyboardFocus) { throw 'Keyboard focus changed' }
