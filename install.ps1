# Installs the latest release of urepo into ~\.urepo\bin on Windows:
#
#   irm https://github.com/2xf-org/urepo/releases/latest/download/install.ps1 | iex
#
# It reads the release's SHA256SUMS, downloads the Windows archive, checks it,
# and puts ~\.urepo\bin on the user's Path, and on $env:GITHUB_PATH when it is
# set. A workspace that pins another version gets it from the installed urepo,
# which downloads that release on first use. Windows on Arm runs the x64 build.

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $releases = 'https://github.com/2xf-org/urepo/releases/latest/download'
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
            throw "urepo install: the latest release has no archive for $target"
        }
        $name = $file -replace '\.zip$', ''
        $version = $name -replace '^urepo-v', '' -replace "-$target$", ''

        $archive = Join-Path $work $file
        Invoke-WebRequest -UseBasicParsing -Uri "$releases/$file" -OutFile $archive
        $actual = (Get-FileHash -Algorithm SHA256 -Path $archive).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            throw "urepo install: $file does not match SHA256SUMS: expected sha256:$expected, got sha256:$actual"
        }
        Expand-Archive -Path $archive -DestinationPath $work -Force
        $program = Join-Path (Join-Path $work $name) 'urepo.exe'
        if (-not (Test-Path -Path $program -PathType Leaf)) {
            throw "urepo install: $file has no $name\urepo.exe"
        }

        $bin = Join-Path (Join-Path $HOME '.urepo') 'bin'
        New-Item -ItemType Directory -Path $bin -Force | Out-Null
        Copy-Item -Path $program -Destination (Join-Path $bin 'urepo.exe') -Force

        if ($env:GITHUB_PATH) {
            [IO.File]::AppendAllText($env:GITHUB_PATH, "$bin`n")
        }
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $entries = @($userPath -split ';' | Where-Object { $_ })
        if ($entries -notcontains $bin) {
            [Environment]::SetEnvironmentVariable('Path', (@($bin) + $entries) -join ';', 'User')
        }
        if (@($env:Path -split ';') -notcontains $bin) {
            $env:Path = "$bin;$env:Path"
        }
        Write-Host "urepo: installed $version in $bin"
    }
    finally {
        Remove-Item -Path $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
