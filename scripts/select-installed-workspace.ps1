param(
    [Parameter(Mandatory)][int]$AppPid,
    [Parameter(Mandatory)][string]$Folder
)
$ErrorActionPreference = 'Stop'
# Scope native window lookup to the application's own folder chooser. UI Automation
# desktop-wide traversal can stall on other applications, and the chooser can expose
# its native Edit and Button controls without accessibility patterns.
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class WorkspaceDialogWindow {
    private delegate bool EnumWindowsCallback(IntPtr window, IntPtr parameter);
    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsCallback callback, IntPtr parameter);
    [DllImport("user32.dll")]
    private static extern bool EnumChildWindows(IntPtr parent, EnumWindowsCallback callback, IntPtr parameter);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr window, StringBuilder title, int capacity);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr window, StringBuilder name, int capacity);
    [DllImport("user32.dll")]
    private static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr wParam,
        string lParam, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);

    public static IntPtr Find(int processId) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, parameter) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner != (uint)processId) return true;
            var title = new StringBuilder(256);
            GetWindowText(window, title, title.Capacity);
            if (title.ToString() != "Open workspace") return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    private static IntPtr FindControl(IntPtr dialog, int id, string className) {
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(dialog, (window, parameter) => {
            if (GetDlgCtrlID(window) != id) return true;
            var name = new StringBuilder(64);
            GetClassName(window, name, name.Capacity);
            if (name.ToString() != className) return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    public static bool Select(IntPtr dialog, string folder) {
        IntPtr field = FindControl(dialog, 1152, "Edit");
        IntPtr confirm = FindControl(dialog, 1, "Button");
        if (field == IntPtr.Zero || confirm == IntPtr.Zero) return false;
        const uint WM_SETTEXT = 0x000C;
        const uint BM_CLICK = 0x00F5;
        const uint SMTO_BLOCK_ABORTIFHUNG = 0x0003;
        IntPtr result;
        if (SendMessageTimeout(field, WM_SETTEXT, IntPtr.Zero, folder,
            SMTO_BLOCK_ABORTIFHUNG, 2000, out result) == IntPtr.Zero || result == IntPtr.Zero)
            return false;
        return PostMessage(confirm, BM_CLICK, IntPtr.Zero, IntPtr.Zero);
    }
}
"@
$deadline = [DateTime]::UtcNow.AddSeconds(10)
do {
    $handle = [WorkspaceDialogWindow]::Find($AppPid)
    if ($handle -ne [IntPtr]::Zero) { break }
    Start-Sleep -Milliseconds 100
} while ([DateTime]::UtcNow -lt $deadline)
if ($handle -eq [IntPtr]::Zero) { throw 'The application folder chooser did not appear.' }

for ($attempt = 0; $attempt -lt 3; $attempt++) {
    if (-not [WorkspaceDialogWindow]::Select($handle, $Folder)) {
        Start-Sleep -Milliseconds 250
        continue
    }
    $selectionDeadline = [DateTime]::UtcNow.AddSeconds(1)
    do {
        $handle = [WorkspaceDialogWindow]::Find($AppPid)
        if ($handle -eq [IntPtr]::Zero) { return }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $selectionDeadline)
}
throw 'The application folder chooser did not close after selecting the fixture.'
