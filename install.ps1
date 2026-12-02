# Installs Feather for the current user on Windows, without admin rights.
#
#   irm https://raw.githubusercontent.com/HorusExE69/feather/main/install.ps1 | iex
#
# Puts feather.exe and its short name fth in %LOCALAPPDATA%\Programs\Feather,
# adds that folder to the user's PATH, makes a Start menu entry with the icon,
# and copies the Claude SKILL to ~\.claude\skills\feather. Run it again to
# update.
#
# Settings (environment variables, set before running):
#   $env:FEATHER_VERSION = "v0.1.0"   a release tag instead of the latest
#   $env:FEATHER_ARCHIVE = "C:\...\feather-windows-x86_64.zip"   no download
#   $env:FEATHER_UNINSTALL = "1"      removes what this script installed

$ErrorActionPreference = "Stop"
$Repo = "HorusExE69/feather"
$Dir = Join-Path $env:LOCALAPPDATA "Programs\Feather"
$Shortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Feather.lnk"
$Skill = Join-Path $HOME ".claude\skills\feather"

function Remove-FromPath {
    $path = [Environment]::GetEnvironmentVariable("Path", "User")
    if ($path) {
        $kept = ($path -split ";") | Where-Object { $_ -and ($_ -ne $Dir) }
        [Environment]::SetEnvironmentVariable("Path", ($kept -join ";"), "User")
    }
}

if ($env:FEATHER_UNINSTALL -eq "1") {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $Dir, $Shortcut
    if (Test-Path (Join-Path $Skill ".installed-by-feather")) {
        Remove-Item -Recurse -Force $Skill
    }
    Remove-FromPath
    Write-Host "Feather est désinstallé (la config dans %APPDATA%\feather reste)."
    return
}

$Work = Join-Path ([IO.Path]::GetTempPath()) ("feather-install-" + [Guid]::NewGuid())
New-Item -ItemType Directory -Force $Work | Out-Null
try {
    $Zip = Join-Path $Work "feather.zip"
    if ($env:FEATHER_ARCHIVE) {
        Copy-Item $env:FEATHER_ARCHIVE $Zip
    } else {
        if ($env:FEATHER_VERSION) {
            $Url = "https://github.com/$Repo/releases/download/$($env:FEATHER_VERSION)/feather-windows-x86_64.zip"
        } else {
            $Url = "https://github.com/$Repo/releases/latest/download/feather-windows-x86_64.zip"
        }
        Write-Host "Téléchargement de $Url"
        $ProgressPreference = "SilentlyContinue"   # much faster in Windows PowerShell
        Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Zip
    }
    $Unpacked = Join-Path $Work "x"
    Expand-Archive -Path $Zip -DestinationPath $Unpacked -Force
    if (-not (Test-Path (Join-Path $Unpacked "feather.exe"))) { throw "l'archive ne contient pas feather.exe" }

    # A running Feather locks its .exe: renaming it is allowed, and the next
    # launch gets the new one.
    New-Item -ItemType Directory -Force $Dir | Out-Null
    $Exe = Join-Path $Dir "feather.exe"
    if (Test-Path $Exe) {
        Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $Dir "feather.old.exe")
        Rename-Item $Exe "feather.old.exe"
    }
    Copy-Item (Join-Path $Unpacked "feather.exe") $Exe
    Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $Dir "feather.old.exe")
    Copy-Item -Force (Join-Path $Unpacked "feather.ico") $Dir -ErrorAction SilentlyContinue
    Set-Content -Encoding ASCII (Join-Path $Dir "fth.cmd") "@`"%~dp0feather.exe`" %*"

    # On the user's PATH, for `feather .` and `fth` in a new terminal.
    $path = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not (($path -split ";") -contains $Dir)) {
        [Environment]::SetEnvironmentVariable("Path", (($path, $Dir) | Where-Object { $_ }) -join ";", "User")
        $env:Path = "$env:Path;$Dir"
    }

    # Start menu.
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($Shortcut)
    $link.TargetPath = $Exe
    $link.WorkingDirectory = $HOME
    $link.IconLocation = Join-Path $Dir "feather.ico"
    $link.Description = "Feather, un éditeur de code rapide et minimaliste"
    $link.Save()

    # The SKILL for Claude Code (a copy: links need admin rights on Windows).
    # A folder of the user's own is left alone.
    $from = Join-Path $Unpacked "skill"
    if (Test-Path $from) {
        if ((Test-Path $Skill) -and -not (Test-Path (Join-Path $Skill ".installed-by-feather"))) {
            Write-Host "SKILL : $Skill existe déjà, laissé tel quel."
        } else {
            Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $Skill
            New-Item -ItemType Directory -Force (Split-Path $Skill) | Out-Null
            Copy-Item -Recurse $from $Skill
            New-Item -ItemType File -Force (Join-Path $Skill ".installed-by-feather") | Out-Null
        }
    }

    Write-Host ""
    Write-Host "Feather est installé dans $Dir (feather et fth)."
    Write-Host "Ouvre un nouveau terminal et lance : feather ."
} finally {
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue $Work
}
