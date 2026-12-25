# A first look at Panda, the application, on a Windows with a screen:
#
#   scripts/windows-smoke.ps1 SETUP OUT      # SETUP: Panda-windows-ARCH-setup.exe
#
# installs it as a person's own (no window, no administrator), and asks what
# scripts/mac-smoke asks of the Mac's, and what Windows adds: Markdown files
# are offered to it and what opens them is left alone, a window of it comes on
# the screen, its server listens on the loopback address only and answers
# nothing without its secret, the folder is in the recent list, the menus open
# and take their keys, the Site view shows, a second start hands its file to the first, a file is
# shown in File Explorer and its path copied, it ends with
# its last window, nothing on the disk holds the server's secret, and the
# uninstaller takes the program away and leaves the person's drafts. OUT gets
# pictures of the screen. "ok" and "FAIL" lines; ends with status 1 after any
# FAIL. For CI's Windows (.github/workflows/release.yml), whose account has
# no Panda of its own: it installs one, and removes it.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [Parameter(Mandatory)] [string] $Out
)
$ErrorActionPreference = 'Stop'
$Setup = (Resolve-Path $Setup).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$script:fails = 0

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Screen1 {
    delegate bool Each(IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr l);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr w, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    public static string[] Titles(uint pid) {
        var found = new List<string>();
        EnumWindows((w, l) => {
            uint p; GetWindowThreadProcessId(w, out p);
            if (p == pid && IsWindowVisible(w)) {
                var s = new StringBuilder(512); GetWindowText(w, s, 512);
                // (the second starts' mailbox: see-through, of no size)
                if (s.Length > 0 && !s.ToString().EndsWith("-siw")) found.Add(s.ToString());
            }
            return true;
        }, IntPtr.Zero);
        return found.ToArray();
    }
    public static string Front() {
        var s = new StringBuilder(512); GetWindowText(GetForegroundWindow(), s, 512); return s.ToString();
    }
}
'@

function Check([string] $Name, [scriptblock] $That) {
    $ok = $false
    try { $ok = [bool](& $That) } catch { Write-Host "     $_" }
    if ($ok) { Write-Host "ok   $Name" } else { Write-Host "FAIL $Name"; $script:fails++ }
}
# true as soon as $That is, within $Seconds
function Within([int] $Seconds, [scriptblock] $That) {
    $until = (Get-Date).AddSeconds($Seconds)
    while ($true) {
        if (& $That) { return $true }
        if ((Get-Date) -gt $until) { return $false }
        Start-Sleep -Milliseconds 500
    }
}
function Picture([string] $Name, [int] $After = 1) {
    Start-Sleep -Seconds $After
    $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $image = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($image)
    $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $image.Save((Join-Path $Out "$Name.png"))
}
# What comes to the front unasked on GitHub's Windows 11 and takes the keys:
# a new account's privacy settings (WWAHost), then the Start menu, and a
# terminal with WSL's offer to update itself (release.yml ends those). Not on
# a person's computer, whose terminal it would be.
function Unasked([string[]] $Names) {
    if (-not $env:GITHUB_ACTIONS) { return }
    $them = Get-Process $Names -ErrorAction SilentlyContinue
    if ($them) { $them | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 3 }
}
function Key([string] $Keys) {
    [System.Windows.Forms.SendKeys]::SendWait($Keys)
    Start-Sleep -Seconds 1
}
function Titles { [Screen1]::Titles([uint32] $script:panda.Id) }
function Titled([string] $Like) { (Titles) -match $Like }
function Said([string] $What) { Write-Host "     $What; in front: $([Screen1]::Front()); windows: $((Titles) -join ' | ')" }

# (the page's addresses are http://127.0.0.1:PORT/SECRET/)
function Kept {
    Get-ChildItem -Recurse -File -Force $own, (Join-Path $env:TEMP 'panda*') -ErrorAction SilentlyContinue |
        Where-Object { Select-String -Quiet -LiteralPath $_.FullName -Encoding latin1 -Pattern '127\.0\.0\.1:[0-9]+/[0-9a-f]{32}' }
}
# (the Site view's: a program of Panda's own, started for a library)
function Worker([string] $For) {
    Get-CimInstance Win32_Process -Filter "Name = 'panda-site.exe'" | Where-Object CommandLine -like "*$For*"
}
# (the processor's time it has had: the same after a few seconds, the page is made)
function Spent { (Worker 'library' | Measure-Object -Sum { $_.KernelModeTime + $_.UserModeTime }).Sum }
function Rested { $before = Spent; Start-Sleep -Seconds 4; $before -gt 0 -and (Spent) -eq $before }

$own = Join-Path $env:LOCALAPPDATA 'dev.kolen.panda'
$program = Join-Path $env:LOCALAPPDATA 'Panda'
$app = Join-Path $program 'panda-app.exe'
$classes = 'HKCU:\Software\Classes'
$before = (Get-ItemProperty -ErrorAction SilentlyContinue "$classes\.md").'(default)'

Unasked WWAHost
Unasked StartMenuExperienceHost, SearchHost, WindowsTerminal
$p = Start-Process $Setup '/S' -PassThru -Wait
Check 'installed for the person alone' { $p.ExitCode -eq 0 -and (Test-Path $app) }
Check 'offered for Markdown files' {
    (Get-Item "$classes\.md\OpenWithProgids").GetValueNames() -contains 'Panda.Markdown'
}
Check 'what opens Markdown files is left alone' {
    (Get-ItemProperty "$classes\.md").'(default)' -eq $before
}
Check 'in the Start menu' {
    Get-ChildItem -Recurse "$env:APPDATA\Microsoft\Windows\Start Menu\Programs" -Filter 'Panda.lnk'
}
# (its usage, once its libraries are loaded)
Check "the Site view's worker starts" {
    ((& (Join-Path $program 'panda-site.exe') 2>&1) -join "`n") -match 'usage: panda-site'
}

$library = Join-Path $Out 'library'
New-Item -ItemType Directory -Force $library | Out-Null
Set-Content (Join-Path $library 'note.md') "# A note`n`nSome *text*, and `$x^2`$."
Set-Content (Join-Path $library 'parasite.toml') "[site]`ntitle = `"A site`"`n`n[[collections]]`ndir = `"`""
$alone = Join-Path $Out 'alone.md'
Set-Content $alone 'Alone.'

$script:panda = Start-Process $app "`"$library`"" -PassThru
Check 'a window of it on the screen, titled by its library' { Within 180 { Titled 'library · Panda$' } }
$ports = { Get-NetTCPConnection -State Listen -OwningProcess $script:panda.Id -ErrorAction SilentlyContinue }
Check 'its server on the loopback address only' {
    $found = & $ports
    $found -and -not ($found | Where-Object LocalAddress -ne '127.0.0.1')
}
Check 'nothing answered without the secret' {
    $port = @(& $ports)[0].LocalPort
    (curl.exe -s -o NUL -w '%{http_code}' "http://127.0.0.1:$port/") -eq '404'
}
Check 'the folder in the recent list' {
    Within 20 { Select-String -Quiet -SimpleMatch 'library' (Join-Path $own 'data\recent.json') }
}
Picture 'window' 5
Said 'before the keys'
Key '%f'
Picture 'menu-file'
Key '{ESC}'
Key '{ESC}'
Key '{F10}'
Picture 'menu-f10'
Key '{ESC}'
Key '^,'
Check 'Ctrl+, opens the settings' { Within 20 { Titled 'settings\.json · Drafts · Panda$' } }
Picture 'settings' 3
Said 'settings'
Key '^w'
Start-Sleep -Seconds 1
Key '^w'
Check 'Ctrl+W closes the tab, then the window' { Within 20 { @(Titles).Count -eq 1 } }
Said 'after Ctrl+W'

Push-Location $library
$second = Start-Process $app 'note.md' -PassThru -WorkingDirectory $library
Pop-Location
Check 'a second start ends' { $second.WaitForExit(30000) }
Check 'its note shown by the first' { Within 20 { Titled 'note\.md · library · Panda$' } }
Picture 'note' 3
$note = Join-Path $library 'note.md'
Key '+%c'
Check 'Shift+Alt+C copies its path' { Within 10 { (Get-Clipboard -Raw) -eq $note } }
# (File Explorer's windows, each with what is selected in it)
$folders = { (New-Object -ComObject Shell.Application).Windows() }
Key '+%r'
Check 'Shift+Alt+R shows it selected in File Explorer' {
    Within 30 { & $folders | Where-Object { @($_.Document.SelectedItems() | ForEach-Object Path) -contains $note } }
}
Picture 'explorer' 2
& $folders | ForEach-Object { $_.Quit() }
Start-Sleep -Seconds 2
(New-Object -ComObject WScript.Shell).AppActivate($script:panda.Id) | Out-Null
Said 'after File Explorer'
# (View > Site View, the menu's third; the keys once more if nothing starts:
# after File Explorer the V of Alt+V was lost once, and File's third item chosen)
foreach ($try in 1, 2) {
    Key '%v'
    Key '{DOWN}'
    Key '{DOWN}'
    Key '{ENTER}'
    if (Within 30 { Worker '' }) { break }
    Said "no Site view after its keys, try $try"
    Key '{ESC}'
    Key '{ESC}'
}
# (pandoc's wasm is compiled first, which takes a slow machine minutes; no
# worker starts where that was stopped, at site.rs's SITE_PREPARE_TIME)
Check "the Site view's program at work" { Within 60 { Worker '' } }
Picture 'preparing' 3
$began = Get-Date
Check "the Site view's worker at work" { Within 660 { Worker 'library' } }
Write-Host "     after $([int]((Get-Date) - $began).TotalSeconds) s"
Check 'its page made' { Within 120 { Rested } }
Picture 'site' 3
$third = Start-Process $app "`"$alone`"" -PassThru
Check 'a file alone has its own window' { Within 30 { Titled 'alone\.md · Panda$' } }
Picture 'alone' 3
Said 'alone'
Key '{F11}'
Picture 'full-screen'
Key '{F11}'
Key '^+w'
Check 'one window closed' { Within 20 { @(Titles).Count -eq 1 } }
Check 'it is still there' { -not $script:panda.HasExited }
Said 'before the last'
Key '^+w'
Check 'it ends with its last window' { $script:panda.WaitForExit(20000) }
Check 'and its worker with it' { Within 20 { -not (Worker '') } }

$script:panda = Start-Process $app -PassThru
Check 'started with nothing named, it shows what it showed last' { Within 180 { Titled 'Panda$' } }
Picture 'again' 3
Get-Process -Id $script:panda.Id | ForEach-Object { $_.CloseMainWindow() } | Out-Null
Check 'it ends when its window is closed' { $script:panda.WaitForExit(20000) }

if (-not $script:panda.HasExited) { $script:panda.Kill() }
Start-Sleep -Seconds 3
Check 'what it keeps is there' { Test-Path (Join-Path $own 'data\recent.json') }
Check "the server's secret on no disk" {
    $kept = Kept
    $kept | ForEach-Object { Write-Host "     $($_.FullName)" }
    -not $kept
}
# (whom its folders let in: the access lists, for the log)
$own, (Join-Path $own 'data'), (Join-Path $own 'Drafts') | ForEach-Object { icacls $_ }

$p = Start-Process (Join-Path $program 'uninstall.exe') "/S _?=$program" -PassThru -Wait
Check 'uninstalled, the drafts and the history left' {
    -not (Test-Path $app) -and (Test-Path (Join-Path $own 'Drafts')) -and (Test-Path (Join-Path $own 'data')) -and
        -not (Test-Path "$classes\Panda.Markdown")
}
exit [int]($script:fails -gt 0)
