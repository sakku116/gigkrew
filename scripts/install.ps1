param(
    [string]$Version = 'latest',
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'GigKrew\bin'),
    [string]$Repo = 'sakku116/gigkrew',
    [string]$ReleaseBase = '',
    [switch]$NoPath,
    [switch]$NoShortcut
)

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$headers = @{ 'User-Agent' = 'gigkrew-install' }
if (-not [string]::IsNullOrWhiteSpace($env:GITHUB_TOKEN)) {
    $headers['Authorization'] = "Bearer $($env:GITHUB_TOKEN)"
}

$base = $ReleaseBase.TrimEnd('/')

if ($Version -eq 'latest') {
    $latestUrl = if ($base) { "$base/latest.json" } else { "https://api.github.com/repos/$Repo/releases/latest" }
    $release = Invoke-RestMethod -Uri $latestUrl -Headers $headers -UseBasicParsing
    if ([string]::IsNullOrWhiteSpace($release.tag_name)) {
        throw "Could not resolve latest release tag from $latestUrl."
    }
    $tag = 'v' + $release.tag_name.TrimStart('v')
} else {
    if ([string]::IsNullOrWhiteSpace($Version)) {
        throw 'Version must not be empty.'
    }
    $tag = 'v' + $Version.TrimStart('v')
}

$archive = "gigkrew-$tag-windows-x86_64.zip"
$downloadBase = if ($base) { "$base/$tag" } else { "https://github.com/$Repo/releases/download/$tag" }
$archiveUrl = "$downloadBase/$archive"
$sumsUrl = "$downloadBase/SHA256SUMS.txt"

$tmpDir = Join-Path ([IO.Path]::GetTempPath()) ("gigkrew-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null

try {
    $archivePath = Join-Path $tmpDir $archive
    $sumsPath = Join-Path $tmpDir 'SHA256SUMS.txt'
    $extractDir = Join-Path $tmpDir 'extract'

    Write-Host "Downloading gigkrew $tag (windows-x86_64)..."
    Invoke-WebRequest -Uri $archiveUrl -OutFile $archivePath -Headers $headers -UseBasicParsing
    Invoke-WebRequest -Uri $sumsUrl -OutFile $sumsPath -Headers $headers -UseBasicParsing

    $expected = $null
    foreach ($line in (Get-Content -LiteralPath $sumsPath)) {
        if ($line -match '^([a-fA-F0-9]{64}) [ *](.+)$' -and $matches[2].Trim() -ceq $archive) {
            $expected = $matches[1]
            break
        }
    }
    if (-not $expected) {
        throw "Checksum for $archive not found in SHA256SUMS.txt."
    }

    $actual = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash
    if ($actual -ine $expected) {
        throw "SHA-256 mismatch for $archive (expected $expected, got $actual)."
    }

    Expand-Archive -LiteralPath $archivePath -DestinationPath $extractDir -Force

    $exeSource = Join-Path $extractDir 'gigkrew.exe'
    if (-not (Test-Path -LiteralPath $exeSource)) {
        throw "Archive $archive does not contain gigkrew.exe."
    }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    $exeTarget = Join-Path $InstallDir 'gigkrew.exe'
    Copy-Item -LiteralPath $exeSource -Destination $exeTarget -Force

    $setupSource = Join-Path $extractDir 'setup-reaper.ps1'
    if (Test-Path -LiteralPath $setupSource) {
        Copy-Item -LiteralPath $setupSource -Destination (Join-Path $InstallDir 'setup-reaper.ps1') -Force
    }

    if (-not $NoPath) {
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        $entries = if ($userPath) { @($userPath -split ';' | Where-Object { $_ -ne '' }) } else { @() }
        $normalizedDir = $InstallDir.TrimEnd('\')
        $hasDir = $false
        foreach ($entry in $entries) {
            if ($entry.TrimEnd('\') -ieq $normalizedDir) {
                $hasDir = $true
                break
            }
        }
        if (-not $hasDir) {
            [Environment]::SetEnvironmentVariable('Path', (($entries + $InstallDir) -join ';'), 'User')
            Write-Host "Added $InstallDir to your User PATH. Restart your terminal if gigkrew is not recognized."
        }
    }

    if (-not $NoShortcut -and -not $ReleaseBase) {
        try {
            $programsDir = [Environment]::GetFolderPath('Programs')
            if ($programsDir) {
                $shortcutPath = Join-Path $programsDir 'GigKrew.lnk'
                $ws = New-Object -ComObject WScript.Shell
                $shortcut = $ws.CreateShortcut($shortcutPath)
                $shortcut.TargetPath = $exeTarget
                $shortcut.WorkingDirectory = $InstallDir
                $shortcut.Description = 'GigKrew: Mobile REAPER remote and live mixing companion'
                $shortcut.Save()
                Write-Host "Created Start Menu shortcut: GigKrew"
            }
        } catch {
            Write-Warning "Could not create Start Menu shortcut: $($_.Exception.Message)"
        }
    }

    Write-Host "Installed gigkrew $tag to $exeTarget"
    Write-Host "Next steps for REAPER Native:"
    Write-Host "  1. Enable Preferences -> Control/OSC/web -> Add -> Web browser interface (port 8080)."
    Write-Host "  2. Launch GigKrew from the Start Menu (or run 'gigkrew') and click Install FX Helper if prompted."
    Write-Host "  3. Restart REAPER once, then scan the QR code from your phone."
} finally {
    Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
