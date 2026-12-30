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

$target = [long]$env:YUYIB_TEXT_PROBE_HANDLE
$owner = [int]$env:YUYIB_TEXT_PROBE_PID
if (!$target -or $owner -le 0) { throw 'Expected an explicit window handle and process id' }
# The managed ValuePattern client implicitly focuses the target. Import
# IUIAutomation2 from Windows in memory and disable focus on this client only.
# Acquire the value provider before creating the managed TextPattern client.
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;

public static class AutomationTypes {
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr handle, out uint process);

    [DllImport("oleaut32.dll", CharSet = CharSet.Unicode, PreserveSig=false)]
    static extern void LoadTypeLibEx(string file, int mode, out ITypeLib library);

    public static Type GetClient() {
        ITypeLib lib;
        LoadTypeLibEx(System.IO.Path.Combine(Environment.SystemDirectory, "UIAutomationCore.dll"), 2, out lib);
        ITypeInfo info;
        var id = new Guid("34723aff-0c9d-49d0-9896-7ab52df8cd8a");
        lib.GetTypeInfoOfGuid(ref id, out info);
        IntPtr ptr = Marshal.GetComInterfaceForObject(info, typeof(ITypeInfo));
        try { return Marshal.GetTypeForITypeInfo(ptr); }
        finally { Marshal.Release(ptr); }
    }
}
"@
[uint32]$actual = 0
if (![AutomationTypes]::GetWindowThreadProcessId([IntPtr]$target, [ref]$actual) -or $actual -ne $owner) {
    throw 'Window owner changed before connecting'
}
$automation = [AutomationTypes]::GetClient().Assembly
$client = [Activator]::CreateInstance($automation.GetType('UIAutomationClient.CUIAutomation8Class'))
$focusSetting = $automation.GetType('UIAutomationClient.IUIAutomation2').GetProperty('AutoSetFocus')
$focusSetting.SetValue($client, 0)
if ($focusSetting.GetValue($client) -ne 0) { throw 'Unable to disable automatic focus' }
$elementType = $automation.GetType('UIAutomationClient.IUIAutomationElement')
$root = $client.ElementFromHandle([IntPtr]$target)
if ($elementType.GetProperty('CurrentNativeWindowHandle').GetValue($root) -ne [IntPtr]$target -or
    $elementType.GetProperty('CurrentProcessId').GetValue($root) -ne $owner) { throw 'Different value target' }
$condition = $client.CreatePropertyCondition([Windows.Automation.AutomationElement]::NameProperty.Id, 'Note')
$children = [UIAutomationClient.TreeScope]::TreeScope_Children
$edit = $elementType.GetMethod('FindFirst').Invoke($root, @($children, $condition))
if (!$edit -or $elementType.GetProperty('CurrentProcessId').GetValue($edit) -ne $owner) {
    throw 'Unexpected value provider'
}
$pattern = $elementType.GetMethod('GetCurrentPattern').Invoke($edit, @([Windows.Automation.ValuePattern]::Pattern.Id))
$set = $automation.GetType('UIAutomationClient.IUIAutomationValuePattern').GetMethod('SetValue')

$window = [Windows.Automation.AutomationElement]::FromHandle([IntPtr]$target)
if ($window.Current.ProcessId -ne $owner -or
    $window.Current.NativeWindowHandle -ne $target) { throw 'Unexpected window or owner' }
$field = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Note')
$note = $window.FindFirst([Windows.Automation.TreeScope]::Children, $field)
if (!$note -or $note.Current.ProcessId -ne $owner) { throw 'Editable field unavailable' }
if ($window.Current.HasKeyboardFocus -or $note.Current.HasKeyboardFocus) { throw 'Unexpected keyboard focus' }
Write-Output "UI Automation target HWND=$target PID=$owner"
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
