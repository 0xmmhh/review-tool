# Plays scripts\install.ps1 against a pretend Windows PC, to see what it looks
# like: every question, command preview, error and way out, without installing
# or changing anything. It is the real installer: only the Sys-* functions that
# touch the system are replaced, so the screens are exactly the real ones.
#
#   .\scripts\install-demo.ps1            pick a situation from a list
#   .\scripts\install-demo.ps1 5          play situation 5
#   .\scripts\install-demo.ps1 5 -Yes     the same, with REVIEW_YES (no questions)
param(
    [string]$Situation = '',
    [switch]$Yes
)

$env:REVIEW_LIB = '1'
. (Join-Path $PSScriptRoot 'install.ps1')
Remove-Item Env:\REVIEW_LIB -ErrorAction SilentlyContinue

$env:REVIEW_VERSION = 'v0.1.0-beta.1'
$env:REVIEW_BASE_URL = 'https://github.com/0xmmhh/review-tool/releases/download/v0.1.0-beta.1'
$env:REVIEW_INSTALL_DIR = Join-Path $env:LOCALAPPDATA 'Programs\Review'

# --- the pretend system -----------------------------------------------------
$script:S = @{}
$script:Hash = '9F2C1D7A45BE03A1C8D6E4F7B2A09D3E5C1F8A6B7D4E2F0A1B3C5D7E9F102468'

function Demo-Reset {
    $script:S = @{
        Git = $true; Gh = $true; Winget = $true; Scoop = $false; Choco = $false
        Signed = $true; Fail = 0; Failed = $false; Net = $true; SumOk = $true
        Tty = $true; LoginOk = $true
    }
}
function Nap([int]$Ms = 400) { Start-Sleep -Milliseconds $Ms }

function Sys-OsVer { return '10.0.26100' }
function Sys-Arch { return 'AMD64' }
function Sys-Tty { return $script:S.Tty }
function Sys-Has([string]$Name) {
    switch ($Name) {
        'git' { return $script:S.Git }
        'gh' { return $script:S.Gh }
        'winget' { return $script:S.Winget }
        'scoop' { return $script:S.Scoop }
        'choco' { return $script:S.Choco }
    }
    return $true
}
function Sys-Ver([string]$Name) {
    if ($Name -eq 'git') { return '2.47.1.windows.1' }
    return '2.62.0'
}
function Sys-RefreshPath { }
function Sys-GhSignedIn { return $script:S.Signed }

# A failing install command: the first time only (Fail = 2), or always (1).
function Demo-Fails {
    if ($script:S.Fail -eq 1 -or ($script:S.Fail -eq 2 -and -not $script:S.Failed)) {
        $script:S.Failed = $true
        return $true
    }
    return $false
}

function Sys-Run([string]$Command) {
    if ($Command -like 'winget install*') {
        if (Demo-Fails) {
            Write-Host 'Failed when searching source; results will not be included: winget'
            Nap
            Write-Host 'An unexpected error occurred while executing the command:'
            Write-Host '0x8a15000f : Data required by the source is missing'
            return -1978335217
        }
        $isGit = $Command -like '*Git.Git*'
        if ($isGit) { Write-Host 'Found Git [Git.Git] Version 2.47.1' } else { Write-Host 'Found GitHub CLI [GitHub.cli] Version 2.62.0' }
        Write-Host 'This application is licensed to you by its owner.'
        Nap
        Write-Host 'Downloading https://github.com/...'
        Write-Host '  ##############################  100%'
        Nap 600
        Write-Host 'Successfully verified installer hash'
        Write-Host 'Starting package install...'
        Nap 700
        Write-Host 'Successfully installed'
        if ($isGit) { $script:S.Git = $true } else { $script:S.Gh = $true }
        return 0
    }
    if ($Command -like 'scoop install*') {
        if (Demo-Fails) {
            Write-Host "Couldn't find manifest for 'gh'."
            return 1
        }
        Write-Host 'Installing ''gh'' (2.62.0) [64bit] from ''main'' bucket'
        Nap 600
        Write-Host "'gh' (2.62.0) was installed successfully!"
        $script:S.Gh = $true
        return 0
    }
    Write-Host ('demo: no pretend output for: ' + $Command)
    return 1
}

function Sys-RunTty([string]$Command) {
    Write-Host '? Where do you use GitHub? GitHub.com'
    Write-Host '? What is your preferred protocol for Git operations on this host? HTTPS'
    Write-Host '? How would you like to authenticate GitHub CLI? Login with a web browser'
    Nap
    Write-Host '! First copy your one-time code: 4F2A-9C1D'
    Write-Host '- Press Enter to open github.com in your browser...'
    Nap 800
    if (-not $script:S.LoginOk) {
        Write-Host 'error: the login was cancelled'
        return 1
    }
    Write-Host 'Authentication complete.'
    Write-Host 'Logged in as demo-user'
    $script:S.Signed = $true
    return 0
}

function Sys-Fetch([string]$Url, [string]$File) {
    Nap 400
    if (-not $script:S.Net) { throw 'The remote name could not be resolved: github.com' }
    if ($File -like '*SHA256SUMS') {
        Set-Content -Path $File -Value ($script:Hash.ToLower() + '  Review-windows-x86_64.zip')
    } else {
        Set-Content -Path $File -Value 'demo'
    }
}
function Sys-Sha256([string]$File) {
    if ($script:S.SumOk) { return $script:Hash }
    return '000000000000000000000000000000000000000000000000000000DEADBEEF'
}
function Sys-Install([string]$Zip, [string]$Dir) { Nap 500 }

# --- the situations ---------------------------------------------------------

function Demo-Describe([string]$Title, [string]$Text) {
    Write-Host ''
    Write-Host ('  ' + $Title) -ForegroundColor White
    Write-Host ('  ' + $Text)
}

function Demo-Scenario([string]$N) {
    Demo-Reset
    switch ($N) {
        '1' { Demo-Describe '1. Everything is already installed' 'git and gh are there and gh is signed in: the installer says little and installs Review.' }
        '2' {
            Demo-Describe '2. gh is missing, winget is available' 'Answer y to install gh with winget, or n to see what happens when you decline.'
            $script:S.Gh = $false
        }
        '3' {
            Demo-Describe '3. git and gh are missing, winget is available' 'Two commands, one question; Windows may ask for permission for git.'
            $script:S.Git = $false; $script:S.Gh = $false; $script:S.Signed = $false
        }
        '4' {
            Demo-Describe '4. gh is missing and there is no package manager' 'It says where to get winget, git and gh, and carries on.'
            $script:S.Gh = $false; $script:S.Winget = $false
        }
        '5' {
            Demo-Describe '5. The install command fails (then works on the second try)' 'Pick r to run it again, c to continue without gh, q to quit.'
            $script:S.Gh = $false; $script:S.Fail = 2
        }
        '6' {
            Demo-Describe '6. gh is installed but not signed in' 'The installer offers gh auth login. Answer y, or n to do it later.'
            $script:S.Signed = $false
        }
        '7' {
            Demo-Describe '7. The login is cancelled' 'gh auth login fails; the installer carries on and says how to sign in later.'
            $script:S.Signed = $false; $script:S.LoginOk = $false
        }
        '8' {
            Demo-Describe '8. The download fails (no network)' 'A clear error with where to look, and nothing is installed.'
            $script:S.Net = $false
        }
        '9' {
            Demo-Describe '9. The checksum does not match' 'The file is refused and nothing is installed.'
            $script:S.SumOk = $false
        }
        '10' {
            Demo-Describe '10. No terminal to ask on (piped, no REVIEW_YES)' 'It does not install git or gh and prints the commands to run yourself.'
            $script:S.Gh = $false; $script:S.Tty = $false
        }
        '11' {
            Demo-Describe '11. Only Scoop is installed, gh is missing' 'The same flow with the commands of Scoop.'
            $script:S.Gh = $false; $script:S.Winget = $false; $script:S.Scoop = $true
        }
        default { return $false }
    }
    return $true
}

function Demo-Menu {
    Write-Host ''
    Write-Host '  Review installer: demo' -ForegroundColor White
    Write-Host '  Nothing here installs or changes anything. Pick a situation to play:'
    Write-Host ''
    Write-Host '      1   Everything is already installed'
    Write-Host '      2   gh is missing, winget is available'
    Write-Host '      3   git and gh are missing, winget is available'
    Write-Host '      4   gh is missing and there is no package manager'
    Write-Host '      5   The install command fails (then works on the second try)'
    Write-Host '      6   gh is installed but not signed in'
    Write-Host '      7   The login is cancelled'
    Write-Host '      8   The download fails (no network)'
    Write-Host '      9   The checksum does not match'
    Write-Host '      10  No terminal to ask on (piped, no REVIEW_YES)'
    Write-Host '      11  Only Scoop is installed, gh is missing'
    Write-Host '      q   Quit'
    Write-Host ''
    return (Read-Host '  Your choice')
}

if ($Situation -eq '') { $Situation = Demo-Menu }
if ($Situation -eq 'q' -or $Situation -eq '') { return }
if (-not (Demo-Scenario $Situation)) {
    Write-Host ('demo: no situation "' + $Situation + '" (1-11)')
    return
}
if ($Yes) { $env:REVIEW_YES = '1' }

Write-Host ''
Write-Host '  ----- DEMO: a pretend Windows PC, nothing is installed or changed -----' -ForegroundColor Yellow
Rv-Main
Write-Host '  ----- DEMO ends here -----' -ForegroundColor Yellow
Write-Host ''
Remove-Item Env:\REVIEW_VERSION, Env:\REVIEW_BASE_URL, Env:\REVIEW_INSTALL_DIR, Env:\REVIEW_YES -ErrorAction SilentlyContinue
