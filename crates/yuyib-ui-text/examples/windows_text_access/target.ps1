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
$set = $automation.GetType('UIAutomationClient.IUIAutomationValuePattern').GetMethod('SetValue')

function Get-TextValueProvider([Windows.Automation.AutomationProperty] $Property, [string] $Identifier) {
    $condition = $client.CreatePropertyCondition($Property.Id, $Identifier)
    $children = [UIAutomationClient.TreeScope]::TreeScope_Children
    $edit = $elementType.GetMethod('FindFirst').Invoke($root, @($children, $condition))
    if (!$edit -or $elementType.GetProperty('CurrentProcessId').GetValue($edit) -ne $owner) {
        throw 'Unexpected value provider'
    }
    $elementType.GetMethod('GetCurrentPattern').Invoke($edit, @([Windows.Automation.ValuePattern]::Pattern.Id))
}

function Get-TextWindow {
    $window = [Windows.Automation.AutomationElement]::FromHandle([IntPtr]$target)
    if ($window.Current.ProcessId -ne $owner -or
        $window.Current.NativeWindowHandle -ne $target) { throw 'Unexpected window or owner' }
    $window
}
Write-Output "UI Automation target HWND=$target PID=$owner"
