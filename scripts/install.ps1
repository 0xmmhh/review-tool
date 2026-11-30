# Install Review on Windows from the latest GitHub release (T-177).
#   irm https://github.com/0xmmhh/review/releases/latest/download/install.ps1 | iex
# Puts review.exe in %LOCALAPPDATA%\Programs\Review, adds a Start menu
# shortcut and that folder to the user's PATH (so `review` works in a terminal).
# Overrides, for tests and forks: REVIEW_REPO, REVIEW_BASE_URL, REVIEW_INSTALL_DIR.
$ErrorActionPreference = 'Stop'

$repo = if ($env:REVIEW_REPO) { $env:REVIEW_REPO } else { '0xmmhh/review' }
$base = if ($env:REVIEW_BASE_URL) { $env:REVIEW_BASE_URL } else { "https://github.com/$repo/releases/latest/download" }
$dir = if ($env:REVIEW_INSTALL_DIR) { $env:REVIEW_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\Review' }

if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    Write-Warning "Review is built for x64; on $($env:PROCESSOR_ARCHITECTURE) it runs under emulation."
}

$zip = 'Review-windows-x86_64.zip'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ("review-install-" + [guid]::NewGuid())
New-Item -ItemType Directory -Force $tmp | Out-Null
try {
    Write-Host "Downloading $zip ..."
    Invoke-WebRequest "$base/$zip" -OutFile (Join-Path $tmp $zip) -UseBasicParsing
    Invoke-WebRequest "$base/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS') -UseBasicParsing

    # The file must match the published checksum.
    $want = (Get-Content (Join-Path $tmp 'SHA256SUMS') |
        Where-Object { $_ -match "\s\*?$([regex]::Escape($zip))$" } |
        ForEach-Object { ($_ -split '\s+')[0] }) | Select-Object -First 1
    if (-not $want) { throw "no checksum for $zip in SHA256SUMS" }
    $got = (Get-FileHash (Join-Path $tmp $zip) -Algorithm SHA256).Hash
    if ($got -ne $want.ToUpper()) { throw "checksum mismatch for $zip" }

    # A running Review keeps review.exe locked.
    Get-Process review -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -like "$dir*" } | Stop-Process -Force

    New-Item -ItemType Directory -Force $dir | Out-Null
    Expand-Archive (Join-Path $tmp $zip) -DestinationPath $dir -Force
    $exe = Join-Path $dir 'review.exe'
    # Downloaded files carry the web mark; drop it so SmartScreen asks once at most.
    Unblock-File $exe

    $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Review.lnk'
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($menu)
    $link.TargetPath = $exe
    $link.WorkingDirectory = $env:USERPROFILE
    $link.Save()

    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not (($path -split ';') -contains $dir)) {
        [Environment]::SetEnvironmentVariable('Path', ($path.TrimEnd(';') + ";$dir").TrimStart(';'), 'User')
        Write-Host "Added $dir to your PATH (open a new terminal to use 'review')."
    }

    Write-Host "Installed Review in $dir. Start it from the Start menu or run: review"
    Write-Host "It needs the GitHub CLI: winget install --id GitHub.cli, then gh auth login"
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
