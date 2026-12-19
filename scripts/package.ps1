#requires -Version 7.0
# Run after scripts/build.ps1.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.IO.Compression

$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'target'
$dist = Join-Path $target 'dist'
$work = Join-Path $target ("bundle-" + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $work 'files'
$check = Join-Path $work 'extracted'

$semverPattern = '\A(?<major>0|[1-9][0-9]*)\.(?<minor>0|[1-9][0-9]*)\.(?<patch>0|[1-9][0-9]*)(?:-(?<prerelease>(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*))?(?:\+(?<build>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?\z'

function Get-PackageVersion {
    param([Parameter(Mandatory)][string]$ManifestPath)
    $section = ''
    $packageVersions = [System.Collections.Generic.List[string]]::new()
    foreach ($line in [IO.File]::ReadAllLines($ManifestPath)) {
        if ($line -match '^\s*\[([^\[\]]+)\]\s*(?:#.*)?$') {
            $section = $Matches[1].Trim()
            continue
        }
        if ($section -ceq 'package' -and $line -match '^\s*version\s*=\s*"([^"]*)"\s*(?:#.*)?$') {
            $packageVersions.Add($Matches[1])
        }
    }
    if ($packageVersions.Count -ne 1) {
        throw "Expected exactly one [package] version in $ManifestPath, found $($packageVersions.Count)"
    }
    return $packageVersions[0]
}

function Get-SortedNameKey {
    param([string[]]$Names)
    $list = [System.Collections.Generic.List[string]]::new()
    foreach ($name in $Names) { $list.Add([string]$name) }
    $list.Sort([System.StringComparer]::Ordinal)
    return ($list -join "`n")
}

function Assert-ExactNameSet {
    param([string[]]$Actual, [string[]]$Expected, [string]$Label)
    $actualKey = Get-SortedNameKey -Names $Actual
    $expectedKey = Get-SortedNameKey -Names $Expected
    if ($actualKey -cne $expectedKey) {
        throw "$Label mismatch. Expected: [$($expectedKey.Replace("`n", ', '))]; Actual: [$($actualKey.Replace("`n", ', '))]"
    }
}

function Assert-SafeRelativePath {
    param([string]$Name, [string]$Label)
    if ([string]::IsNullOrWhiteSpace($Name) -or $Name.Contains('\') -or $Name.Contains(':') -or
        $Name.StartsWith('/') -or [IO.Path]::IsPathRooted($Name) -or $Name -match '[\x00-\x1f]') {
        throw "Unsafe $Label path '$Name'"
    }
    foreach ($segment in $Name.Split('/')) {
        if ($segment -eq '' -or $segment -eq '.' -or $segment -eq '..') {
            throw "Unsafe $Label path '$Name'"
        }
    }
}

$failure = $null
try {
    $statusOutput = & git -C $root status --porcelain --untracked-files=no
    if ($LASTEXITCODE -ne 0) { throw "git status failed in $root" }
    $dirtyEntries = @($statusOutput | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    if ($dirtyEntries.Count -gt 0) {
        throw "Refusing to package from a checkout with dirty tracked files:`n$($dirtyEntries -join "`n")"
    }

    $rootTomlPath = Join-Path $root 'Cargo.toml'
    $coreTomlPath = Join-Path $root 'crates/lng-core/Cargo.toml'
    $lockPath = Join-Path $root 'Cargo.lock'

    $version = Get-PackageVersion -ManifestPath $rootTomlPath
    $versionMatch = [regex]::Match($version, $semverPattern)
    if (-not $versionMatch.Success) { throw "Root package version '$version' is not strict SemVer" }

    $coreVersion = Get-PackageVersion -ManifestPath $coreTomlPath
    if ($coreVersion -cne $version) {
        throw "Version mismatch: Cargo.toml has '$version' but crates/lng-core/Cargo.toml has '$coreVersion'"
    }

    $rootToml = [IO.File]::ReadAllText($rootTomlPath)
    $coreDependency = [regex]::Match($rootToml, '(?m)^\s*lng-core\s*=\s*\{([^}]*)\}\s*$')
    if (-not $coreDependency.Success -or
        $coreDependency.Groups[1].Value -match '\bversion\s*=' -or
        $coreDependency.Groups[1].Value -notmatch '\bpath\s*=\s*"crates/lng-core"') {
        throw 'Cargo.toml must reference lng-core as a versionless path dependency at "crates/lng-core"'
    }

    $lockText = [IO.File]::ReadAllText($lockPath)
    foreach ($packageName in @('lng', 'lng-core')) {
        $lockPattern = '(?m)^\[\[package\]\]\r?\nname = "' + [regex]::Escape($packageName) + '"\r?\nversion = "([^"]+)"'
        $lockMatches = [regex]::Matches($lockText, $lockPattern)
        if ($lockMatches.Count -ne 1) {
            throw "Expected exactly one '$packageName' package entry in Cargo.lock, found $($lockMatches.Count)"
        }
        $lockVersion = $lockMatches[0].Groups[1].Value
        if ($lockVersion -cne $version) {
            throw "Cargo.lock version mismatch for '$packageName': '$lockVersion' (expected '$version')"
        }
    }

    $major = [int]$versionMatch.Groups['major'].Value
    $minor = [int]$versionMatch.Groups['minor'].Value
    if ($major -eq 10) { $guide = 'V10.md' }
    elseif ($major -eq 9) { $guide = 'V9.md' }
    elseif ($major -eq 8 -and $minor -eq 1) { $guide = 'V81.md' }
    else { throw "No release guide configured for version $version (major=$major, minor=$minor)" }
    $guidePath = Join-Path $root $guide
    if (-not (Test-Path -LiteralPath $guidePath -PathType Leaf)) {
        throw "Missing release guide $guide for version $version (expected $guidePath)"
    }

    $name = "LNG-v$version-Windows-x64.zip"
    $distZip = Join-Path $dist $name
    $distSha = "$distZip.sha256"
    $distSourceCommit = Join-Path $dist 'SOURCE-COMMIT.txt'

    $files = [ordered]@{}
    $files['lng.exe'] = Join-Path $target 'release/lng.exe'
    $files['plugins/LNG/LNG.dll'] = Join-Path $target 'release/examples/lng_npp.dll'
    $files[$guide] = $guidePath
    $files['THIRD-PARTY-NOTICES.txt'] = Join-Path $root 'THIRD-PARTY-NOTICES.txt'

    foreach ($entry in $files.GetEnumerator()) {
        if (-not (Test-Path -LiteralPath $entry.Value -PathType Leaf)) {
            throw "Missing input for $($entry.Key): $($entry.Value). Run scripts/build.ps1 first."
        }
    }

    New-Item -ItemType Directory -Path (Join-Path $stage 'plugins/LNG') -Force | Out-Null
    New-Item -ItemType Directory -Path $check -Force | Out-Null

    # Remove stale release artifacts only from target/dist.
    if (-not (Test-Path -LiteralPath $dist -PathType Container)) {
        New-Item -ItemType Directory -Path $dist -Force | Out-Null
    }
    $distFull = [IO.Path]::GetFullPath($dist).TrimEnd([IO.Path]::DirectorySeparatorChar, [IO.Path]::AltDirectorySeparatorChar)
    foreach ($stale in Get-ChildItem -LiteralPath $dist -File -Force) {
        if ($stale.Name -like '*.zip' -or $stale.Name -like '*.sha256' -or $stale.Name -ceq 'SOURCE-COMMIT.txt') {
            $staleFull = [IO.Path]::GetFullPath($stale.FullName)
            if ([IO.Path]::GetDirectoryName($staleFull) -ine $distFull) {
                throw "Refusing to remove file outside target/dist: $staleFull"
            }
            Remove-Item -LiteralPath $staleFull -Force
        }
    }

    # Copy payload into staging and reject leaked build/account paths in binaries.
    $hygienePrefixes = @($HOME, $env:USERPROFILE, $root) |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) } |
        Select-Object -Unique
    foreach ($entry in $files.GetEnumerator()) {
        if ($entry.Key -match '\.(exe|dll)$') {
            $bytes = [IO.File]::ReadAllBytes($entry.Value)
            $strings = [Text.Encoding]::UTF8.GetString($bytes).Replace([string][char]0, '')
            foreach ($prefix in $hygienePrefixes) {
                foreach ($candidate in @($prefix, $prefix.Replace('\', '/'))) {
                    if ($strings.Contains($candidate, [StringComparison]::OrdinalIgnoreCase)) {
                        throw "Found an absolute build path in $($entry.Key). Use scripts/build.ps1."
                    }
                }
            }
        }
        Copy-Item -LiteralPath $entry.Value -Destination (Join-Path $stage $entry.Key)
    }

    $sumLines = [System.Collections.Generic.List[string]]::new()
    foreach ($entry in $files.GetEnumerator()) {
        $hash = (Get-FileHash -LiteralPath (Join-Path $stage $entry.Key) -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($hash -cnotmatch '\A[0-9a-f]{64}\z') { throw "Unexpected SHA-256 value for $($entry.Key)" }
        $sumLines.Add("$hash  $($entry.Key)")
    }
    [IO.File]::WriteAllText((Join-Path $stage 'SHA256SUMS'), (($sumLines -join "`n") + "`n"), [Text.Encoding]::ASCII)

    # Build a deterministic entry list with explicit forward-slash paths (no directory entries).
    $zip = Join-Path $work $name
    $zipEntries = [ordered]@{}
    foreach ($entryName in @($files.Keys)) { $zipEntries[$entryName] = Join-Path $stage $entryName }
    $zipEntries['SHA256SUMS'] = Join-Path $stage 'SHA256SUMS'
    $zipStream = [IO.File]::Open($zip, [IO.FileMode]::CreateNew, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
    try {
        $archive = [System.IO.Compression.ZipArchive]::new($zipStream, [System.IO.Compression.ZipArchiveMode]::Create, $true)
        try {
            foreach ($entryName in @($zipEntries.Keys)) {
                $zipEntry = $archive.CreateEntry($entryName, [System.IO.Compression.CompressionLevel]::Optimal)
                $inStream = [IO.File]::OpenRead($zipEntries[$entryName])
                try {
                    $outStream = $zipEntry.Open()
                    try { $inStream.CopyTo($outStream) } finally { $outStream.Dispose() }
                } finally { $inStream.Dispose() }
            }
        } finally { $archive.Dispose() }
    } finally { $zipStream.Dispose() }

    # Independently re-open the zip, check its entries and extract it to a fresh directory.
    $expectedZipEntries = @('lng.exe', 'plugins/LNG/LNG.dll', $guide, 'THIRD-PARTY-NOTICES.txt', 'SHA256SUMS')
    $allowedEntries = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($expectedEntry in $expectedZipEntries) { [void]$allowedEntries.Add($expectedEntry) }
    $actualEntries = [System.Collections.Generic.List[string]]::new()
    $checkFull = [IO.Path]::GetFullPath($check).TrimEnd([IO.Path]::DirectorySeparatorChar, [IO.Path]::AltDirectorySeparatorChar)
    $checkPrefix = $checkFull + [IO.Path]::DirectorySeparatorChar
    $zipStream = [IO.File]::OpenRead($zip)
    try {
        $archive = [System.IO.Compression.ZipArchive]::new($zipStream, [System.IO.Compression.ZipArchiveMode]::Read, $true)
        try {
            foreach ($entry in $archive.Entries) {
                $entryName = $entry.FullName
                if ([string]::IsNullOrEmpty($entryName) -or $entryName.EndsWith('/') -or $entryName.EndsWith('\')) {
                    throw "Archive contains an unexpected directory or empty entry '$entryName'"
                }
                Assert-SafeRelativePath -Name $entryName -Label 'archive entry'
                if (-not $allowedEntries.Contains($entryName)) {
                    throw "Unexpected archive entry '$entryName'"
                }
                $actualEntries.Add($entryName)
                $targetPath = [IO.Path]::GetFullPath((Join-Path $checkFull $entryName))
                if (-not $targetPath.StartsWith($checkPrefix, [StringComparison]::Ordinal)) {
                    throw "Archive entry escapes extraction directory: '$entryName'"
                }
                $parent = [IO.Path]::GetDirectoryName($targetPath)
                if ($parent) { [IO.Directory]::CreateDirectory($parent) | Out-Null }
                $inStream = $entry.Open()
                try {
                    $outStream = [IO.File]::Open($targetPath, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
                    try { $inStream.CopyTo($outStream) } finally { $outStream.Dispose() }
                } finally { $inStream.Dispose() }
            }
        } finally { $archive.Dispose() }
    } finally { $zipStream.Dispose() }
    Assert-ExactNameSet -Actual $actualEntries.ToArray() -Expected $expectedZipEntries -Label 'Archive entry set'

    $extractedFiles = [System.Collections.Generic.List[string]]::new()
    foreach ($file in Get-ChildItem -LiteralPath $check -Recurse -File -Force) {
        $extractedFiles.Add([IO.Path]::GetRelativePath($check, $file.FullName).Replace('\', '/'))
    }
    Assert-ExactNameSet -Actual $extractedFiles.ToArray() -Expected $expectedZipEntries -Label 'Extracted file set'

    # Parse SHA256SUMS line by line and recompute every hash from the extracted files.
    $sumLinesReloaded = [IO.File]::ReadAllLines((Join-Path $check 'SHA256SUMS'), [Text.Encoding]::ASCII)
    $checksumPaths = [System.Collections.Generic.List[string]]::new()
    $seenChecksumPaths = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($line in $sumLinesReloaded) {
        $lineMatch = [regex]::Match($line, '\A([0-9a-f]{64})  ([^\r\n]+)\z')
        if (-not $lineMatch.Success) { throw "Invalid SHA256SUMS line: '$line'" }
        $expectedHash = $lineMatch.Groups[1].Value
        $relativePath = $lineMatch.Groups[2].Value
        Assert-SafeRelativePath -Name $relativePath -Label 'SHA256SUMS'
        if ($relativePath -ceq 'SHA256SUMS') { throw 'SHA256SUMS must not list itself' }
        if (-not $seenChecksumPaths.Add($relativePath)) { throw "Duplicate SHA256SUMS entry '$relativePath'" }
        $checksumPaths.Add($relativePath)
        $checksumTarget = Join-Path $check $relativePath
        if (-not (Test-Path -LiteralPath $checksumTarget -PathType Leaf)) {
            throw "SHA256SUMS lists missing file '$relativePath'"
        }
        $actualHash = (Get-FileHash -LiteralPath $checksumTarget -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualHash -cne $expectedHash) { throw "SHA256SUMS hash mismatch for '$relativePath'" }
    }
    Assert-ExactNameSet -Actual $checksumPaths.ToArray() -Expected @($files.Keys) -Label 'SHA256SUMS entry set'

    # Publish zip, write and reload the external checksum file.
    Copy-Item -LiteralPath $zip -Destination $distZip -Force
    $distZipFull = (Resolve-Path -LiteralPath $distZip).ProviderPath
    $zipHash = (Get-FileHash -LiteralPath $distZipFull -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($zipHash -cnotmatch '\A[0-9a-f]{64}\z') { throw "Unexpected zip SHA-256 value '$zipHash'" }
    if ([IO.Path]::GetFileName($distSha) -cne "$name.sha256") {
        throw "Unexpected external checksum filename '$distSha'"
    }
    [IO.File]::WriteAllText($distSha, "$zipHash  $name`n", [Text.Encoding]::ASCII)

    $reloadedShaText = [IO.File]::ReadAllText($distSha, [Text.Encoding]::ASCII)
    $shaMatch = [regex]::Match($reloadedShaText, '\A([0-9a-f]{64})  ([^\r\n]+)\r?\n?\z')
    if (-not $shaMatch.Success) { throw "External checksum file '$name.sha256' has invalid format" }
    if ($shaMatch.Groups[1].Value -cne $zipHash) { throw "External checksum hash mismatch for '$name'" }
    if ($shaMatch.Groups[2].Value -cne $name) { throw "External checksum filename mismatch: '$($shaMatch.Groups[2].Value)'" }
    if ((Get-FileHash -LiteralPath $distZipFull -Algorithm SHA256).Hash.ToLowerInvariant() -cne $shaMatch.Groups[1].Value) {
        throw "Zip hash does not match reloaded external checksum for '$name'"
    }

    # Record the actual checkout commit alongside the release candidate artifacts.
    $commitOutput = & git -C $root rev-parse HEAD 2>$null
    if ($LASTEXITCODE -ne 0) { throw "git rev-parse HEAD failed in $root" }
    $commit = (($commitOutput | Out-String).Trim())
    if ($commit -cnotmatch '\A(?:[0-9a-f]{40}|[0-9a-f]{64})\z') {
        throw "Unexpected git rev-parse HEAD output: '$commit'"
    }
    $sourceCommitContent = "commit=$commit`nversion=$version`n"
    [IO.File]::WriteAllText($distSourceCommit, $sourceCommitContent, [Text.Encoding]::ASCII)
    $reloadedSourceCommit = [IO.File]::ReadAllText($distSourceCommit, [Text.Encoding]::ASCII)
    if ($reloadedSourceCommit -cne $sourceCommitContent) { throw 'Failed to reload SOURCE-COMMIT.txt intact' }

    Write-Output "$zipHash  $name"
}
catch {
    $failure = $_
}
finally {
    if (Test-Path -LiteralPath $work) {
        $workFull = [IO.Path]::GetFullPath($work)
        $targetFull = [IO.Path]::GetFullPath($target).TrimEnd([IO.Path]::DirectorySeparatorChar, [IO.Path]::AltDirectorySeparatorChar)
        if ([IO.Path]::GetDirectoryName($workFull) -ine $targetFull -or [IO.Path]::GetFileName($workFull) -notlike 'bundle-*') {
            Write-Warning "Skipping cleanup of unexpected staging path '$workFull'"
        }
        else {
            Remove-Item -LiteralPath $workFull -Recurse -Force
        }
    }
}
if ($null -ne $failure) {
    [Console]::Error.WriteLine("package.ps1: ERROR: " + $failure.Exception.Message)
    exit 1
}
exit 0
