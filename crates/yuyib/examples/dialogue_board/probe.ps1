trap {
    Write-Output ("Dialogue probe at line " + $_.InvocationInfo.ScriptLineNumber + " " + $_.Exception.Message)
    exit 1
}

# target.ps1 supplies the exact HWND and PID and a COM client with AutoSetFocus off.
$window = Get-TextWindow
$key = [Windows.Automation.AutomationElement]::AutomationIdProperty
$scope = [Windows.Automation.TreeScope]::Children
$local = [Windows.Automation.TreeScope]::Element -bor $scope
$focused = [Windows.Automation.PropertyCondition]::new(
    [Windows.Automation.AutomationElement]::HasKeyboardFocusProperty, $true)
$invoke = $automation.GetType('UIAutomationClient.IUIAutomationInvokePattern').GetMethod('Invoke')

function Assert-BoardIsolation {
    [uint32]$currentOwner = 0
    if (![AutomationTypes]::GetWindowThreadProcessId([IntPtr]$target, [ref]$currentOwner) -or
        $currentOwner -ne $owner -or $focusSetting.GetValue($client) -ne 0 -or
        $elementType.GetProperty('CurrentNativeWindowHandle').GetValue($root) -ne [IntPtr]$target -or
        $elementType.GetProperty('CurrentProcessId').GetValue($root) -ne $owner) {
        throw 'Dialogue target or focus policy changed'
    }
    # Never inspect the foreground window or the desktop-wide focused element.
    if ($window.FindFirst($local, $focused)) { throw 'The hidden editor acquired keyboard focus' }
}

function Wait-BoardControl([int]$Number, [string]$Label,
    [ValidateSet('Ready', 'Present', 'Inactive', 'Absent')][string]$State = 'Ready') {
    $id = 'ui:' + $Number.ToString('x16')
    Wait-TextCondition {
        try {
            $node = $window.FindFirst($scope, [Windows.Automation.PropertyCondition]::new($key, $id))
            if (!$node) { return $State -in 'Absent', 'Inactive' }
            # While a modal closes UIA can still return a retiring provider.
            # For absence only a missing result counts. Never act on stale data.
            if ($State -eq 'Absent') { return $false }
            $actualOwner = $node.Current.ProcessId
            $actualId = $node.Current.AutomationId
            if (!$actualOwner -or !$actualId) { return $false }
            if ($actualOwner -ne $owner -or $actualId -cne $id -or
                $node.Current.HasKeyboardFocus) { throw "Unexpected dialogue control $id (PID $actualOwner, id $actualId)" }
            if ($node.Current.Name -cne $Label) { return $false }
            return $State -eq 'Present' -or $node.Current.IsEnabled -eq ($State -eq 'Ready')
        } catch [Windows.Automation.ElementNotAvailableException] {
            # A new scene replaced the element during a read. Never retry an action.
            return $false
        }
    } "Expected dialogue control $Number '$Label' to be $State"
}

function Invoke-BoardControl([int]$Number, [string]$Label) {
    # Only the navigation and in-memory actions below. Never invoke Save Copy (15).
    if ($Number -notin 12, 13, 14, 20, 22, 23, 30, 32, 33, 51, 100, 101) {
        throw "Unexpected dialogue action $Number"
    }
    Wait-BoardControl $Number $Label
    Assert-BoardIsolation
    $id = 'ui:' + $Number.ToString('x16')
    $condition = $client.CreatePropertyCondition($key.Id, $id)
    $children = [UIAutomationClient.TreeScope]::TreeScope_Children
    $node = $elementType.GetMethod('FindFirst').Invoke($root, @($children, $condition))
    if (!$node -or $elementType.GetProperty('CurrentProcessId').GetValue($node) -ne $owner -or
        $elementType.GetProperty('CurrentAutomationId').GetValue($node) -cne $id -or
        $elementType.GetProperty('CurrentName').GetValue($node) -cne $Label -or
        !$elementType.GetProperty('CurrentIsEnabled').GetValue($node)) { throw "Invalid target $id" }
    $provider = $elementType.GetMethod('GetCurrentPattern').Invoke(
        $node, @([Windows.Automation.InvokePattern]::Pattern.Id))
    if (!$provider) { throw "Missing Invoke pattern for $id" }
    $null = $invoke.Invoke($provider, @())
}

function Wait-BoardField([bool]$Visible) {
    $overlayMatch = [Windows.Automation.PropertyCondition]::new($key, 'overlay')
    Wait-TextCondition {
        try {
            $field = $window.FindFirst($scope, $overlayMatch)
            if (!$Visible) { return !$field }
            if (!$field) { return $false }
            if ($field.Current.ProcessId -ne $owner -or $field.Current.AutomationId -cne 'overlay' -or
                $field.Current.HasKeyboardFocus) { throw 'Unexpected dialogue draft owner or focus' }
            return $field.Current.Name -ceq 'Текст реплики' -and
                $field.Current.ControlType -eq [Windows.Automation.ControlType]::Edit -and $field.Current.IsEnabled
        } catch [Windows.Automation.ElementNotAvailableException] {
            return $false
        }
    } "Dialogue draft did not change visibility to $Visible"
    Assert-BoardIsolation
}

function Assert-BoardRadio {
    Wait-BoardControl 14 'К правкам'
    Wait-BoardControl 100 'Три, Яна. А что?'
    Wait-BoardControl 101 'Как мигает четвёртый?'
    Wait-BoardControl 102 '' Absent
}

function Assert-BoardQuestion {
    Wait-BoardControl 14 'К правкам'
    Wait-BoardControl 101 'Настучи мне ритм.'
    Wait-BoardControl 102 'Вызови катер.'
    Wait-BoardControl 100 '' Absent
}

function Invoke-BoardRhythm {
    Invoke-BoardControl 101 'Настучи мне ритм.'
    Wait-BoardControl 101 'Нет. Иди в Лисью бухту.'
    Invoke-BoardControl 100 'Да. Ответим ему!'
    Wait-BoardControl 100 'Два коротких и долгий.'
    Wait-BoardControl 102 'Вызови катер.'
    Wait-BoardControl 101 '' Absent
}

function Assert-BoardStart([ValidateSet('Radio', 'Question')][string]$Scene) {
    Invoke-BoardControl 14 'Пройти'
    if ($Scene -eq 'Radio') { Assert-BoardRadio } else { Assert-BoardQuestion }
    Invoke-BoardControl 14 'К правкам'
    Wait-BoardControl 14 'Пройти'
}

Assert-BoardIsolation
Wait-BoardControl 10 'Весь граф'
Wait-BoardControl 11 'Найти'
Wait-BoardControl 15 'Сохранить копию' Present
Wait-BoardControl 24 'Голос'
Wait-BoardControl 25 'Добавить ответ'
Wait-BoardControl 22 'В начало' Inactive

Invoke-BoardControl 14 'Пройти'
Assert-BoardRadio
Invoke-BoardControl 100 'Три, Яна. А что?'
Assert-BoardQuestion
Invoke-BoardRhythm
Wait-BoardControl 31 'Сначала'
Invoke-BoardControl 30 'Шаг назад'
Wait-BoardControl 100 'Да. Ответим ему!'
Invoke-BoardControl 30 'Шаг назад'
Assert-BoardQuestion
Invoke-BoardRhythm
Invoke-BoardControl 100 'Два коротких и долгий.'
Wait-BoardControl 101 'Наведи на него катер.'
Wait-BoardControl 102 '' Absent
Invoke-BoardControl 100 'Бери его на борт!'
Wait-BoardControl 32 'Завершить'
Wait-BoardControl 100 '' Absent
Wait-BoardControl 101 '' Absent
Invoke-BoardControl 32 'Завершить'
Wait-BoardControl 33 'Ещё раз'
Wait-BoardControl 32 '' Absent
Invoke-BoardControl 33 'Ещё раз'
Assert-BoardRadio
Invoke-BoardControl 14 'К правкам'

Wait-BoardControl 14 'Пройти'
Wait-BoardControl 12 'Отменить' Inactive
Invoke-BoardControl 23 'Текст'
Wait-BoardControl 50 'Применить' Present
Wait-BoardField $true
$value = Get-TextValueProvider $key 'overlay'
$current = $automation.GetType('UIAutomationClient.IUIAutomationValuePattern').GetProperty('CurrentValue')
$original = $current.GetValue($value)
if (!$original) { throw 'Missing original dialogue text' }
Assert-BoardIsolation
$draft = 'Пробный сигнал. Маяк слышит?'
$null = $set.Invoke($value, @($draft))
Wait-TextCondition { $current.GetValue($value) -ceq $draft } 'The draft was not editable'
Invoke-BoardControl 51 'Отмена'
Wait-BoardField $false
Wait-BoardControl 51 '' Absent
Wait-BoardControl 50 '' Absent
Wait-BoardControl 23 'Текст'
Invoke-BoardControl 23 'Текст'
Wait-BoardField $true
$reopened = Get-TextValueProvider $key 'overlay'
if ($current.GetValue($reopened) -cne $original) { throw 'Cancelled draft was retained' }
Invoke-BoardControl 51 'Отмена'
Wait-BoardField $false
Wait-BoardControl 12 'Отменить' Inactive
Wait-BoardControl 13 'Повторить' Inactive
Wait-BoardControl 22 'В начало' Inactive

# Check the actual start in play mode as well as the history buttons.
Invoke-BoardControl 20 'Следующая'
Wait-BoardControl 22 'В начало'
Wait-BoardControl 21 'Предыдущая'
Invoke-BoardControl 22 'В начало'
Wait-BoardControl 12 'Отменить'
Wait-BoardControl 22 'В начало' Inactive
Assert-BoardStart Question
Invoke-BoardControl 12 'Отменить'
Wait-BoardControl 13 'Повторить'
Wait-BoardControl 12 'Отменить' Inactive
Assert-BoardStart Radio
Invoke-BoardControl 13 'Повторить'
Wait-BoardControl 12 'Отменить'
Wait-BoardControl 13 'Повторить' Inactive
Assert-BoardStart Question
Invoke-BoardControl 12 'Отменить'
Wait-BoardControl 13 'Повторить'
Wait-BoardControl 12 'Отменить' Inactive
Assert-BoardStart Radio
Assert-BoardIsolation
Write-Output 'Verified hidden choices, rewind, ending, draft editing with UIA Value, cancellation and start change with undo/redo/undo'
Write-Output 'Only the hidden dialogue HWND was queried. AutoSetFocus stayed off and the editor never reported focus.'
