# Installs urepo into ~\.urepo\bin on Windows:
#
#   irm https://github.com/2xf-org/urepo/releases/latest/download/install.ps1 | iex
#
# It installs the newest release. $env:UREPO_VERSION = '<version>' installs
# that exact version, such as 202612.5.0, or the release candidate
# 202612.5.0-rc.1. It reads the release's SHA256SUMS, downloads the Windows
# archive, and checks it. Then `urepo install` makes the entries of
# ~\.urepo\bin, one for each program of each known tool. Last, it puts
# ~\.urepo\bin first on the user's Path, and on $env:GITHUB_PATH when it is
# set. Windows on Arm runs the x64 build.

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    if ($env:UREPO_VERSION) {
        $asked = $env:UREPO_VERSION -replace '^v', ''
        $release = "release $asked"
        $releases = "https://github.com/2xf-org/urepo/releases/download/v$asked"
    } else {
        $release = 'the newest release'
        $releases = 'https://github.com/2xf-org/urepo/releases/latest/download'
    }
    $target = 'x86_64-pc-windows-msvc'
    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'urepo install: urepo needs 64-bit Windows'
    }

    $work = Join-Path ([IO.Path]::GetTempPath()) ('urepo-' + [Guid]::NewGuid())
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        $sums = Join-Path $work 'SHA256SUMS'
        Invoke-WebRequest -UseBasicParsing -Uri "$releases/SHA256SUMS" -OutFile $sums

        $expected = $null
        $file = $null
        foreach ($line in Get-Content -Path $sums) {
            if ($line -match "^([0-9a-f]{64}) [ *]?(urepo-v\S+-$target\.zip)$") {
                $expected = $Matches[1]
                $file = $Matches[2]
                break
            }
        }
        if (-not $file) {
            throw "urepo install: $release has no archive for $target"
        }
        $name = $file -replace '\.zip$', ''
        $version = $name -replace '^urepo-v', '' -replace "-$target$", ''

        $archive = Join-Path $work $file
        Invoke-WebRequest -UseBasicParsing -Uri "$releases/$file" -OutFile $archive
        $actual = (Get-FileHash -Algorithm SHA256 -Path $archive).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            throw "urepo install: $file does not match SHA256SUMS: expected sha256:$expected, got sha256:$actual"
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($archive, $work)
        $program = Join-Path (Join-Path $work $name) 'urepo.exe'
        if (-not (Test-Path -Path $program -PathType Leaf)) {
            throw "urepo install: $file has no $name\urepo.exe"
        }

        $bin = Join-Path (Join-Path $HOME '.urepo') 'bin'
        New-Item -ItemType Directory -Path $bin -Force | Out-Null
        # A running .exe cannot be overwritten, but it can be renamed. So the
        # old file moves aside, and the new file moves into place.
        $installed = Join-Path $bin 'urepo.exe'
        $new = "$installed.new"
        $old = "$installed.old"
        Copy-Item -Path $program -Destination $new -Force
        Remove-Item -Path $old -Force -ErrorAction SilentlyContinue
        if (Test-Path -Path $installed -PathType Leaf) {
            Move-Item -Path $installed -Destination $old -Force
        }
        Move-Item -Path $new -Destination $installed -Force

        # The temporary folder is outside every repository, so
        # `urepo install` only makes the entries of the folder.
        Push-Location -Path $work
        try {
            & $installed install
            if ($LASTEXITCODE -ne 0) {
                throw "urepo install: urepo install cannot make the entries of $bin"
            }
        }
        finally {
            Pop-Location
        }

        if ($env:GITHUB_PATH) {
            [IO.File]::AppendAllText($env:GITHUB_PATH, "$bin`n")
        }
        # The user's Path is read and written raw, so entries such as
        # %USERPROFILE%\bin stay unexpanded, and a variable set and cleared
        # tells open programs that the environment changed.
        if ([Environment]::OSVersion.Platform -eq 'Win32NT') {
            $environment = Get-Item -LiteralPath 'HKCU:\Environment'
            $raw = $environment.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
            $entries = @($raw -split ';' | Where-Object { $_ })
            if ($entries -notcontains $bin) {
                $joined = (@($bin) + $entries) -join ';'
                Set-ItemProperty -LiteralPath 'HKCU:\Environment' -Name Path -Type ExpandString -Value $joined
                $notice = 'urepo-' + [Guid]::NewGuid()
                [Environment]::SetEnvironmentVariable($notice, '1', 'User')
                [Environment]::SetEnvironmentVariable($notice, $null, 'User')
            }
            if (@($env:Path -split ';') -notcontains $bin) {
                $env:Path = "$bin;$env:Path"
            }
        }
        Write-Host "urepo: installed $version in $bin"
    }
    finally {
        Remove-Item -Path $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
