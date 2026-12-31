# Windows installation script for Rusted Toolbox
#
# Usage:
#   From a PowerShell window:
#     irm https://raw.githubusercontent.com/brenordv/rusted-toolbox/refs/heads/master/convenience-build-windows.ps1 | iex
#   Or from a copy of this file:
#     powershell -ExecutionPolicy Bypass -File .\convenience-build-windows.ps1
#
# This script will:
# 1. Check for git and the Microsoft C++ build tools (it does not install them)
# 2. Check/install Rust via rustup
# 3. Clone/update the repository in CLONE_BASE
# 4. Build the tools
# 5. Copy the tools to INSTALL_DIR and add that folder to the user's PATH
#
# Notes:
# - CLONE_BASE (default: projects in your home folder) and INSTALL_DIR (default: .local\bin in
#   your home folder) can be set as environment variables before the script runs.
# - cat, head, tail, touch, and wc are installed too, because Windows does not have them. The folder goes
#   to the end of PATH, so programs that are already on PATH keep their priority. In PowerShell, cat
#   is an alias of Get-Content: type cat.exe to use the tool.
# - whurl needs libxml2 (from vcpkg) and LLVM to build. When libxml2 is missing or the build fails,
#   the script warns, leaves whurl out, and installs the rest.
# - rustup docs: https://rust-lang.github.io/rustup/installation/windows-msvc.html
#
# Everything runs inside one script block and nothing calls exit: under iex, the settings below
# would stay in the caller's session, and exit would close the caller's window.

& {
    Set-StrictMode -Version Latest
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    # ---------- Config ----------
    $repoUrl = 'https://github.com/brenordv/rusted-toolbox.git'
    $repoName = 'rusted-toolbox'
    $rustupUrl = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe'
    # The triplet that ci.yml and release.yml build whurl with.
    $vcpkgTriplet = 'x64-windows-static-md'

    # ---------- Helpers ----------
    function Write-Status([string]$Message) { Write-Host '[INFO]  ' -ForegroundColor Blue -NoNewline; Write-Host $Message }
    function Write-Success([string]$Message) { Write-Host '[OK]    ' -ForegroundColor Green -NoNewline; Write-Host $Message }
    function Write-Warn([string]$Message) { Write-Host '[WARN]  ' -ForegroundColor Yellow -NoNewline; Write-Host $Message }

    function Test-Command([string]$Name) {
        [bool](Get-Command $Name -CommandType Application -ErrorAction SilentlyContinue)
    }

    # Runs a native program and throws when it fails. Programs such as git and cargo write progress
    # to stderr, which is not an error, so only the exit code counts.
    function Invoke-Native([string]$What, [scriptblock]$Command) {
        $ErrorActionPreference = 'Continue'
        $PSNativeCommandUseErrorActionPreference = $false
        & $Command
        if ($LASTEXITCODE -ne 0) { throw "$What failed (exit code $LASTEXITCODE)" }
    }

    function Get-FolderSetting([string]$Value, [string]$Default) {
        $folder = if ([string]::IsNullOrWhiteSpace($Value)) { $Default } else { $Value }
        $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($folder)
    }

    # ---------- Steps ----------
    function Assert-Windows64 {
        # The registry has the real architecture. A 32-bit PowerShell sees its own in the environment.
        $key = 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
        $architecture = (Get-ItemProperty -Path $key).PROCESSOR_ARCHITECTURE
        if ($architecture -ne 'AMD64') {
            throw "This script supports 64-bit x86 Windows. Detected: $architecture. Prebuilt tools: https://github.com/brenordv/rusted-toolbox/releases/latest"
        }
        Write-Success 'Windows x64 detected'
    }

    function Assert-Git {
        if (-not (Test-Command 'git')) {
            throw "'git' is required. Install it, open a new PowerShell window, and run this script again: winget install --id Git.Git -e --source winget"
        }
    }

    function Assert-BuildTools {
        $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
        $found = ''
        if (Test-Path $vswhere) {
            # Without '-products *', vswhere does not report the standalone Build Tools.
            $found = Invoke-Native 'vswhere' {
                & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
            }
        }
        if ([string]::IsNullOrWhiteSpace($found)) {
            throw "The Microsoft C++ build tools are required. Install them and run this script again: winget install --id Microsoft.VisualStudio.BuildTools --source winget --override `"--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended`""
        }
        Write-Success 'Microsoft C++ build tools found'
    }

    function Install-Rust {
        $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
        $cargoBin = Join-Path $cargoHome 'bin'
        if (-not (Test-Command 'cargo')) {
            # An earlier install can be missing from the PATH of a window that was already open.
            $env:PATH = "$cargoBin;$env:PATH"
        }
        if (Test-Command 'cargo') {
            Write-Success 'Rust is already installed'
            if (-not (Test-Command 'rustup')) {
                Write-Warn 'rustup was not found. The build uses the installed Rust, not the version in rust-toolchain.toml'
            }
        }
        else {
            Write-Status 'Rust not found. Installing via rustup...'
            $folder = Join-Path $env:TEMP ('rustup-' + [guid]::NewGuid().ToString('N'))
            New-Item -ItemType Directory -Path $folder | Out-Null
            try {
                # rustup-init picks what it does from its file name, so the name stays the same.
                $installer = Join-Path $folder 'rustup-init.exe'
                Invoke-WebRequest -UseBasicParsing -Uri $rustupUrl -OutFile $installer
                Invoke-Native 'rustup-init' { & $installer -y | Out-Host }
            }
            finally {
                Remove-Item -Path $folder -Recurse -Force -ErrorAction SilentlyContinue
            }
            if (-not (Test-Command 'cargo')) { throw "cargo was not found in $cargoBin after the installation" }
            Write-Success 'Rust installed'
        }
    }

    # Leaves the current location inside the repository.
    function Update-Repository([string]$CloneBase) {
        New-Item -ItemType Directory -Path $CloneBase -Force | Out-Null
        Set-Location -LiteralPath $CloneBase
        if (Test-Path (Join-Path $repoName '.git')) {
            Write-Status "Updating existing repo: $repoName"
            Set-Location -LiteralPath $repoName
            $changes = Invoke-Native 'git status' { git status --porcelain --untracked-files=no }
            if ($changes) {
                Write-Warn "Stashing local changes. To get them back later, run 'git stash pop' in the repo"
                Invoke-Native 'git stash' { git stash push -m "Auto-stash before update $(Get-Date -Format s)" | Out-Host }
            }
            Invoke-Native 'git pull' { git pull --ff-only origin master | Out-Host }
            Write-Success 'Repository updated'
        }
        else {
            Write-Status "Cloning repo: $repoUrl"
            Invoke-Native 'git clone' { git clone $repoUrl | Out-Host }
            Set-Location -LiteralPath $repoName
            Write-Success 'Repository cloned'
        }
    }

    function Test-Libxml2 {
        if (-not $env:VCPKG_ROOT) { return $false }
        $vcpkg = Join-Path $env:VCPKG_ROOT 'vcpkg.exe'
        if (-not (Test-Path $vcpkg)) { return $false }
        $packages = Invoke-Native 'vcpkg list' { & $vcpkg list libxml2 }
        [bool](@($packages) -match "^libxml2:$vcpkgTriplet\s")
    }

    # Returns a message when whurl was left out, and nothing when it was built.
    # --target-dir keeps the output where Install-Tools reads it, also when CARGO_TARGET_DIR is set.
    function Build-Tools {
        Write-Status 'Building the tools (release). The first build takes a while'
        Invoke-Native 'cargo build' { cargo build --release --locked --target-dir target --workspace --exclude whurl | Out-Host }
        Write-Success 'Build succeeded'

        $help = "To build it, set VCPKG_ROOT, run 'vcpkg install libxml2:$vcpkgTriplet', install LLVM (winget install LLVM.LLVM), and run this script again. A prebuilt whurl is in https://github.com/brenordv/rusted-toolbox/releases/latest"
        $triplet = $env:VCPKGRS_TRIPLET
        $message = $null
        try {
            if (Test-Libxml2) {
                Write-Status 'Building whurl'
                $env:VCPKGRS_TRIPLET = $vcpkgTriplet
                Invoke-Native 'cargo build for whurl' { cargo build --release --locked --target-dir target -p whurl | Out-Host }
                Write-Success 'whurl build succeeded'
            }
            else {
                $message = "Left out: whurl. It needs libxml2 from vcpkg. $help"
            }
        }
        catch {
            $message = "Left out: whurl. $($_.Exception.Message). $help"
        }
        finally {
            $env:VCPKGRS_TRIPLET = $triplet
        }
        $message
    }

    # Returns the names of the tools that could not be replaced.
    function Install-Tools([string]$InstallDir, [bool]$WithWhurl) {
        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
        Write-Status "Installing the tools to $InstallDir"
        $installed = 0
        foreach ($tool in Get-ChildItem -Path 'target\release\*.exe' -File) {
            if (($tool.Name -eq 'whurl.exe') -and (-not $WithWhurl)) { continue }
            try {
                Copy-Item -LiteralPath $tool.FullName -Destination $InstallDir -Force
                $installed++
            }
            catch [System.IO.IOException], [System.UnauthorizedAccessException] {
                Write-Warn "Could not replace $($tool.Name): $($_.Exception.Message)"
                $tool.BaseName
            }
        }
        Write-Success "Installed $installed tool(s)"
    }

    function Add-ToUserPath([string]$Folder) {
        # The raw registry value keeps entries such as %USERPROFILE%\bin unexpanded.
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        try {
            $raw = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            $entries = @($raw -split ';' | Where-Object { $_ } | ForEach-Object { [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') })
            $isOnPath = $entries -contains $Folder.TrimEnd('\')
            if (-not $isOnPath) {
                $new = if ($raw) { $raw.TrimEnd(';') + ';' + $Folder } else { $Folder }
                $key.SetValue('Path', $new, [Microsoft.Win32.RegistryValueKind]::ExpandString)
            }
        }
        finally {
            $key.Dispose()
        }
        if ($isOnPath) {
            Write-Success 'PATH already has the install folder'
            return
        }
        # Setting a user variable tells the running programs that the environment changed. A direct
        # registry write does not.
        $signal = 'RUSTED_TOOLBOX_PATH_CHANGED'
        [Environment]::SetEnvironmentVariable($signal, '1', 'User')
        [Environment]::SetEnvironmentVariable($signal, [NullString]::Value, 'User')
        $env:PATH = "$env:PATH;$Folder"
        Write-Success "Added $Folder to your PATH. Open a new terminal to use it there"
    }

    # ---------- Main ----------
    Write-Status 'Starting the installer for Windows...'
    $installDir = Get-FolderSetting $env:INSTALL_DIR (Join-Path $env:USERPROFILE '.local\bin')
    $cloneBase = Get-FolderSetting $env:CLONE_BASE (Join-Path $env:USERPROFILE 'projects')

    Push-Location
    try {
        Assert-Windows64
        Assert-Git
        Assert-BuildTools
        Install-Rust
        Update-Repository $cloneBase
        $whurlMessage = Build-Tools
        $locked = @(Install-Tools $installDir (-not $whurlMessage))
        Add-ToUserPath $installDir

        if ($whurlMessage) { Write-Warn $whurlMessage }
        if ($locked.Count -gt 0) {
            Write-Warn "Not updated: $($locked -join ', '). Close them and run this script again"
        }
        Write-Success "All done! The tools are in $installDir"
    }
    finally {
        Pop-Location
    }
}
