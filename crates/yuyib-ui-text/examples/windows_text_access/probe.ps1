$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

function Wait-TextCondition([scriptblock] $Condition, [string] $Failure) {
    for ($i = 0; $i -lt 100; $i++) {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 20
    }
    throw $Failure
}

$window = [Windows.Automation.AutomationElement]::FromHandle([IntPtr][long]$env:YUYIB_TEXT_PROBE_HANDLE)
if ($window.Current.ProcessId -ne [int]$env:YUYIB_TEXT_PROBE_PID) { throw 'Unexpected window owner' }
$note = $window.FindFirst([Windows.Automation.TreeScope]::Children, [Windows.Automation.Condition]::TrueCondition)
if (!$note -or $note.Current.Name -ne 'Note') { throw 'Editable field unavailable' }
$bounds = $note.Current.BoundingRectangle
$scale = [double]::Parse($env:YUYIB_TEXT_PROBE_SCALE, [Globalization.CultureInfo]::InvariantCulture)
if ([Math]::Abs($bounds.Width - 364 * $scale) -gt 1 -or
    [Math]::Abs($bounds.Height - 128 * $scale) -gt 1) { throw 'Incorrect physical field size' }
$text = $note.GetCurrentPattern([Windows.Automation.TextPattern]::Pattern)
$value = $note.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
$expected = "A🚀е$([char]0x301)漢`nאב"
if ($text.DocumentRange.GetText(-1) -cne $expected) { throw 'Unexpected document text' }
if ($value.Current.Value -cne $expected) { throw 'Unexpected field value' }

$start = [Windows.Automation.Text.TextPatternRangeEndpoint]::Start
$end = [Windows.Automation.Text.TextPatternRangeEndpoint]::End
$unit = [Windows.Automation.Text.TextUnit]::Character
$range = $text.DocumentRange
$range.MoveEndpointByRange($end, $range, $start)
if ($range.Move($unit, 1) -ne 1) { throw 'Unable to move caret' }
$range.Select()
Wait-TextCondition { $text.GetSelection()[0].Compare($range) } 'Unexpected caret position'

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

$value.SetValue('')
Wait-TextCondition { $text.DocumentRange.GetText(-1) -ceq '' } 'Unable to clear the field'
$value.SetValue('新しい値')
Wait-TextCondition { $text.DocumentRange.GetText(-1) -ceq '新しい値' } 'ValuePattern.SetValue failed'
