# Install or update CodeParity on Windows. Close running CodeParity processes first.
& {
    $ErrorActionPreference = 'Stop'
    $arch = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
    if ($arch -notin 'x64', 'arm64') { throw "Unsupported Windows architecture: $arch" }

    # Resolve once so both downloads come from the same release.
    $repo = 'techtheist/codeparity'
    $tag = (Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest").tag_name
    if (!$tag -or $tag -cnotmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') {
        throw 'Expected a stable GitHub release tag (vMAJOR.MINOR.PATCH).'
    }
    $asset = "codeparity-win32-$arch.exe"
    $url = "https://github.com/$repo/releases/download/$tag/$asset"
    $bin = $env:CODEPARITY_BIN_DIR
    if (!$bin) { $bin = Join-Path $env:LOCALAPPDATA 'CodeParity\bin' }
    [IO.Directory]::CreateDirectory($bin) | Out-Null
    $dest = Join-Path $bin 'codeparity.exe'
    $temp = Join-Path $bin ("codeparity-" + [guid]::NewGuid() + ".exe")
    try {
        Write-Host "Downloading $asset ($tag)"
        Invoke-WebRequest -UseBasicParsing -Uri "$url.sha256" -OutFile "$temp.sha256"
        $check = Get-Content -LiteralPath "$temp.sha256" -Raw
        Invoke-WebRequest -UseBasicParsing -Uri $url -OutFile $temp
        if ((Get-FileHash -LiteralPath $temp -Algorithm SHA256).Hash -ne ($check -split '\s+')[0]) {
            throw "SHA-256 mismatch for $asset"
        }
        $version = (& $temp --version | Out-String).Trim()
        if ($LASTEXITCODE -ne 0 -or $version -ne "codeparity $($tag.Substring(1))") {
            throw "The downloaded binary failed its startup or version check for $tag."
        }
        if ([IO.Directory]::Exists($dest)) { throw "Cannot replace directory $dest" }
        if ([IO.File]::Exists($dest)) {
            [IO.File]::Replace($temp, $dest, [System.Management.Automation.Language.NullString]::Value)
        } else {
            [IO.File]::Move($temp, $dest)
        }
        Write-Host "Installed $version at $dest"
    } finally {
        [IO.File]::Delete($temp)
        [IO.File]::Delete("$temp.sha256")
    }

    if (!$env:CODEPARITY_BIN_DIR) {
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        if (($userPath -split ';') -notcontains $bin) {
            [Environment]::SetEnvironmentVariable('Path', "$bin;$userPath", 'User')
        }
        if (($env:Path -split ';') -notcontains $bin) {
            $env:Path = "$bin;$env:Path"
            Write-Host 'Open a new terminal for other shells to pick up the PATH change.'
        }
    } elseif (($env:Path -split ';') -notcontains $bin) {
        Write-Host "Add $bin to your user PATH to run codeparity."
    }
}
