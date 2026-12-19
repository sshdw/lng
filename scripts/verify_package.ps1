#requires -Version 7.0
<#
.SYNOPSIS
Independently verifies an LNG Windows release archive and its sidecar metadata.

.DESCRIPTION
Verifies the external <zip>.sha256 filename/format/hash, zip readability, exact
archive and extracted entry sets (no extras, duplicates or path traversal),
every SHA256SUMS line and recomputed file hash, and SOURCE-COMMIT.txt format.
When -ExpectedCommit is supplied, SOURCE-COMMIT.txt must match it and the
extracted guide and THIRD-PARTY-NOTICES.txt bytes must match
`git show <ExpectedCommit>:<path>` from -RepoRoot (default: repository root).

Exits 0 on success and 1 with a clear error message on failure.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$ZipPath,
    [string]$ShaPath,
    [string]$ExpectedCommit,
    [string]$ExpectedVersion,
    [string]$RepoRoot
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.IO.Compression

$semverPattern = '\A(?<major>0|[1-9][0-9]*)\.(?<minor>0|[1-9][0-9]*)\.(?<patch>0|[1-9][0-9]*)(?:-(?<prerelease>(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*))?(?:\+(?<build>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?\z'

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

function Expand-VerifiedArchive {
    param(
        [Parameter(Mandatory)][string]$ArchivePath,
        [Parameter(Mandatory)][string]$Destination,
        [Parameter(Mandatory)][string[]]$ExpectedEntries
    )
    $expectedSet = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    foreach ($expectedEntry in $ExpectedEntries) { [void]$expectedSet.Add($expectedEntry) }
    $names = [System.Collections.Generic.List[string]]::new()
    $destRoot = [IO.Path]::GetFullPath($Destination).TrimEnd([IO.Path]::DirectorySeparatorChar, [IO.Path]::AltDirectorySeparatorChar)
    $destPrefix = $destRoot + [IO.Path]::DirectorySeparatorChar
    [IO.Directory]::CreateDirectory($destRoot) | Out-Null
    $stream = [IO.File]::OpenRead($ArchivePath)
    try {
        $archive = [System.IO.Compression.ZipArchive]::new($stream, [System.IO.Compression.ZipArchiveMode]::Read, $true)
        try {
            foreach ($entry in $archive.Entries) {
                $entryName = $entry.FullName
                if ([string]::IsNullOrEmpty($entryName) -or $entryName.EndsWith('/') -or $entryName.EndsWith('\')) {
                    throw "Archive contains an unexpected directory or empty entry '$entryName'"
                }
                Assert-SafeRelativePath -Name $entryName -Label 'archive entry'
                if (-not $expectedSet.Contains($entryName)) {
                    throw "Unexpected archive entry '$entryName'"
                }
                $names.Add($entryName)
                $targetPath = [IO.Path]::GetFullPath((Join-Path $destRoot $entryName))
                if (-not $targetPath.StartsWith($destPrefix, [StringComparison]::Ordinal)) {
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
    } finally { $stream.Dispose() }
    Assert-ExactNameSet -Actual $names.ToArray() -Expected $ExpectedEntries -Label 'Archive entry set'
}

function Get-PackageVersionFromText {
    param(
        [Parameter(Mandatory)][string]$Text,
        [Parameter(Mandatory)][string]$Label
    )
    $section = ''
    $packageVersions = [System.Collections.Generic.List[string]]::new()
    foreach ($line in [regex]::Split($Text, '\r?\n')) {
        if ($line -match '^\s*\[([^\[\]]+)\]\s*(?:#.*)?$') {
            $section = $Matches[1].Trim()
            continue
        }
        if ($section -ceq 'package' -and $line -match '^\s*version\s*=\s*"([^"]*)"\s*(?:#.*)?$') {
            $packageVersions.Add($Matches[1])
        }
    }
    if ($packageVersions.Count -ne 1) {
        throw "Expected exactly one [package] version in $Label, found $($packageVersions.Count)"
    }
    return $packageVersions[0]
}

function Get-GitBlobBytes {
    param(
        [Parameter(Mandatory)][string]$GitRepoRoot,
        [Parameter(Mandatory)][string]$Commit,
        [Parameter(Mandatory)][string]$RepoPath
    )
    $psi = [System.Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = 'git'
    $psi.WorkingDirectory = $GitRepoRoot
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.ArgumentList.Add('show')
    $psi.ArgumentList.Add("${Commit}:${RepoPath}")
    $process = [System.Diagnostics.Process]::Start($psi)
    try {
        $stderrTask = $process.StandardError.ReadToEndAsync()
        $buffer = [IO.MemoryStream]::new()
        try {
            $process.StandardOutput.BaseStream.CopyTo($buffer)
            $bytes = $buffer.ToArray()
        } finally {
            $buffer.Dispose()
        }
        $process.WaitForExit()
        $stderr = $stderrTask.GetAwaiter().GetResult()
        if ($process.ExitCode -ne 0) {
            throw "git show ${Commit}:${RepoPath} failed (exit $($process.ExitCode)): $($stderr.Trim())"
        }
        return ,$bytes
    } finally {
        if (-not $process.HasExited) { $process.Kill() }
        $process.Dispose()
    }
}

function Assert-BytesEqual {
    param(
        [Parameter(Mandatory)][byte[]]$ActualBytes,
        [Parameter(Mandatory)][byte[]]$ExpectedBytes,
        [Parameter(Mandatory)][string]$Label
    )
    if ($ActualBytes.Length -ne $ExpectedBytes.Length) {
        throw "Byte length mismatch for $Label (archive $($ActualBytes.Length) bytes, git $($ExpectedBytes.Length) bytes)"
    }
    for ($i = 0; $i -lt $ActualBytes.Length; $i++) {
        if ($ActualBytes[$i] -ne $ExpectedBytes[$i]) {
            throw "Byte mismatch for $Label at offset $i"
        }
    }
}

$failure = $null
$tempDir = $null
try {
    if (-not (Test-Path -LiteralPath $ZipPath -PathType Leaf)) { throw "Archive not found: $ZipPath" }
    $zipFull = (Resolve-Path -LiteralPath $ZipPath).ProviderPath
    if ([string]::IsNullOrWhiteSpace($ShaPath)) { $ShaPath = "$ZipPath.sha256" }
    if (-not (Test-Path -LiteralPath $ShaPath -PathType Leaf)) { throw "External checksum not found: $ShaPath" }
    $shaFull = (Resolve-Path -LiteralPath $ShaPath).ProviderPath

    $zipName = [IO.Path]::GetFileName($zipFull)
    $shaName = [IO.Path]::GetFileName($shaFull)
    if ($shaName -cne "$zipName.sha256") {
        throw "External checksum filename '$shaName' must be '$zipName.sha256'"
    }
    $nameMatch = [regex]::Match($zipName, '\ALNG-v(.+)-Windows-x64\.zip\z')
    if (-not $nameMatch.Success) {
        throw "Archive filename '$zipName' does not match LNG-v<version>-Windows-x64.zip"
    }
    $version = $nameMatch.Groups[1].Value
    $versionMatch = [regex]::Match($version, $semverPattern)
    if (-not $versionMatch.Success) { throw "Archive version '$version' is not strict SemVer" }
    if (-not [string]::IsNullOrWhiteSpace($ExpectedVersion) -and $version -cne $ExpectedVersion) {
        throw "Archive version '$version' does not match expected version '$ExpectedVersion'"
    }

    $major = [int]$versionMatch.Groups['major'].Value
    $minor = [int]$versionMatch.Groups['minor'].Value
    if ($major -eq 10) { $guide = 'V10.md' }
    elseif ($major -eq 9) { $guide = 'V9.md' }
    elseif ($major -eq 8 -and $minor -eq 1) { $guide = 'V81.md' }
    else { throw "No release guide configured for version $version (major=$major, minor=$minor)" }

    $expectedEntries = @('lng.exe', 'plugins/LNG/LNG.dll', $guide, 'THIRD-PARTY-NOTICES.txt', 'SHA256SUMS')
    $expectedChecksumFiles = @('lng.exe', 'plugins/LNG/LNG.dll', $guide, 'THIRD-PARTY-NOTICES.txt')

    # External checksum file: exact lowercase hash + filename format, matching actual zip bytes.
    $shaText = [IO.File]::ReadAllText($shaFull, [Text.Encoding]::ASCII)
    $shaMatch = [regex]::Match($shaText, '\A([0-9a-f]{64})  ([^\r\n]+)\r?\n?\z')
    if (-not $shaMatch.Success) {
        throw "External checksum '$shaName' has invalid format (expected '<lowercase sha256>  <filename>')"
    }
    $expectedZipHash = $shaMatch.Groups[1].Value
    $listedZipName = $shaMatch.Groups[2].Value
    if ($listedZipName -cne $zipName) {
        throw "External checksum lists '$listedZipName' but archive is '$zipName'"
    }
    $actualZipHash = (Get-FileHash -LiteralPath $zipFull -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualZipHash -cne $expectedZipHash) {
        throw "External checksum mismatch for '$zipName': expected $expectedZipHash, actual $actualZipHash"
    }

    # SOURCE-COMMIT.txt lives next to the zip and records the checkout commit and package version.
    $sourceCommitPath = Join-Path ([IO.Path]::GetDirectoryName($zipFull)) 'SOURCE-COMMIT.txt'
    if (-not (Test-Path -LiteralPath $sourceCommitPath -PathType Leaf)) {
        throw "Missing SOURCE-COMMIT.txt next to archive: $sourceCommitPath"
    }
    $sourceText = [IO.File]::ReadAllText($sourceCommitPath, [Text.Encoding]::ASCII)
    $sourceMatch = [regex]::Match($sourceText, '\Acommit=([0-9a-f]{40}(?:[0-9a-f]{24})?)\r?\nversion=([^\r\n]+)\r?\n?\z')
    if (-not $sourceMatch.Success) {
        throw "SOURCE-COMMIT.txt has invalid format (expected 'commit=<full sha>' then 'version=<version>')"
    }
    $sourceCommit = $sourceMatch.Groups[1].Value
    $sourceVersion = $sourceMatch.Groups[2].Value
    if ($sourceVersion -cne $version) {
        throw "SOURCE-COMMIT.txt version '$sourceVersion' does not match archive version '$version'"
    }

    $hasExpectedCommit = -not [string]::IsNullOrWhiteSpace($ExpectedCommit)
    if ($hasExpectedCommit) {
        if ($ExpectedCommit -cnotmatch '\A(?:[0-9a-f]{40}|[0-9a-f]{64})\z') {
            throw "ExpectedCommit '$ExpectedCommit' is not a full lowercase git commit SHA"
        }
        if ($sourceCommit -cne $ExpectedCommit) {
            throw "SOURCE-COMMIT.txt commit '$sourceCommit' does not match expected commit '$ExpectedCommit'"
        }
    }

    # Extract into a fresh temporary directory and verify archive/entry sets.
    $tempDir = Join-Path ([IO.Path]::GetTempPath()) ("lng-verify-" + [guid]::NewGuid().ToString('N'))
    $extractDir = Join-Path $tempDir 'extracted'
    Expand-VerifiedArchive -ArchivePath $zipFull -Destination $extractDir -ExpectedEntries $expectedEntries

    $actualFiles = [System.Collections.Generic.List[string]]::new()
    foreach ($file in Get-ChildItem -LiteralPath $extractDir -Recurse -File -Force) {
        $actualFiles.Add([IO.Path]::GetRelativePath($extractDir, $file.FullName).Replace('\', '/'))
    }
    Assert-ExactNameSet -Actual $actualFiles.ToArray() -Expected $expectedEntries -Label 'Extracted file set'

    # Parse SHA256SUMS and recompute every hash from the extracted files.
    $extractFull = [IO.Path]::GetFullPath($extractDir).TrimEnd([IO.Path]::DirectorySeparatorChar, [IO.Path]::AltDirectorySeparatorChar)
    $extractPrefix = $extractFull + [IO.Path]::DirectorySeparatorChar
    $sumPath = Join-Path $extractFull 'SHA256SUMS'
    $sumLines = [IO.File]::ReadAllLines($sumPath, [Text.Encoding]::ASCII)
    $checksumPaths = [System.Collections.Generic.List[string]]::new()
    $seenChecksumPaths = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
    foreach ($line in $sumLines) {
        $lineMatch = [regex]::Match($line, '\A([0-9a-f]{64})  ([^\r\n]+)\z')
        if (-not $lineMatch.Success) { throw "Invalid SHA256SUMS line: '$line'" }
        $expectedHash = $lineMatch.Groups[1].Value
        $relativePath = $lineMatch.Groups[2].Value
        Assert-SafeRelativePath -Name $relativePath -Label 'SHA256SUMS'
        if ($relativePath -ceq 'SHA256SUMS') { throw 'SHA256SUMS must not list itself' }
        if (-not $seenChecksumPaths.Add($relativePath)) { throw "Duplicate SHA256SUMS entry '$relativePath'" }
        $checksumPaths.Add($relativePath)
        $checksumTarget = [IO.Path]::GetFullPath((Join-Path $extractFull $relativePath))
        if (-not $checksumTarget.StartsWith($extractPrefix, [StringComparison]::Ordinal)) {
            throw "SHA256SUMS path escapes extraction directory: '$relativePath'"
        }
        if (-not (Test-Path -LiteralPath $checksumTarget -PathType Leaf)) {
            throw "SHA256SUMS lists missing file '$relativePath'"
        }
        $actualHash = (Get-FileHash -LiteralPath $checksumTarget -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualHash -cne $expectedHash) { throw "SHA256SUMS hash mismatch for '$relativePath'" }
    }
    Assert-ExactNameSet -Actual $checksumPaths.ToArray() -Expected $expectedChecksumFiles -Label 'SHA256SUMS entry set'

    # When an expected commit is provided, compare metadata and release payload bytes with the commit.
    if ($hasExpectedCommit) {
        $repo = if ([string]::IsNullOrWhiteSpace($RepoRoot)) { Split-Path -Parent $PSScriptRoot } else { $RepoRoot }
        if (-not (Test-Path -LiteralPath $repo -PathType Container)) { throw "Repository root not found: $repo" }
        $repoFull = (Resolve-Path -LiteralPath $repo).ProviderPath

        $metadataPaths = @('Cargo.toml', 'crates/lng-core/Cargo.toml', 'Cargo.lock', 'assets/lng.manifest')
        $gitBlobs = @{}
        foreach ($relPath in $metadataPaths) {
            $gitBytes = Get-GitBlobBytes -GitRepoRoot $repoFull -Commit $ExpectedCommit -RepoPath $relPath
            $checkoutPath = Join-Path $repoFull $relPath
            if (-not (Test-Path -LiteralPath $checkoutPath -PathType Leaf)) {
                throw "Missing repository file '$relPath' in '$repoFull' for comparison with ${ExpectedCommit}:${relPath}"
            }
            $checkoutBytes = [IO.File]::ReadAllBytes($checkoutPath)
            Assert-BytesEqual -ActualBytes $checkoutBytes -ExpectedBytes $gitBytes -Label "$relPath (checkout vs git ${ExpectedCommit}:${relPath})"
            $gitBlobs[$relPath] = $gitBytes
        }

        $rootCargoText = [Text.Encoding]::UTF8.GetString($gitBlobs['Cargo.toml'])
        $coreCargoText = [Text.Encoding]::UTF8.GetString($gitBlobs['crates/lng-core/Cargo.toml'])
        $lockText = [Text.Encoding]::UTF8.GetString($gitBlobs['Cargo.lock'])
        $manifestText = [Text.Encoding]::UTF8.GetString($gitBlobs['assets/lng.manifest'])

        $rootVersion = Get-PackageVersionFromText -Text $rootCargoText -Label "Cargo.toml at $ExpectedCommit"
        if ($rootVersion -cne $version) {
            throw "Committed Cargo.toml version '$rootVersion' does not match archive version '$version'"
        }
        $coreVersion = Get-PackageVersionFromText -Text $coreCargoText -Label "crates/lng-core/Cargo.toml at $ExpectedCommit"
        if ($coreVersion -cne $version) {
            throw "Committed crates/lng-core/Cargo.toml version '$coreVersion' does not match archive version '$version'"
        }
        $coreDependency = [regex]::Match($rootCargoText, '(?m)^\s*lng-core\s*=\s*\{([^}]*)\}\s*$')
        if (-not $coreDependency.Success -or
            $coreDependency.Groups[1].Value -match '\bversion\s*=' -or
            $coreDependency.Groups[1].Value -notmatch '\bpath\s*=\s*"crates/lng-core"') {
            throw "Committed Cargo.toml must reference lng-core as a versionless path dependency at 'crates/lng-core'"
        }
        foreach ($packageName in @('lng', 'lng-core')) {
            $lockPattern = '(?m)^\[\[package\]\]\r?\nname = "' + [regex]::Escape($packageName) + '"\r?\nversion = "([^"]+)"'
            $lockMatches = [regex]::Matches($lockText, $lockPattern)
            if ($lockMatches.Count -ne 1) {
                throw "Expected exactly one '$packageName' package entry in committed Cargo.lock, found $($lockMatches.Count)"
            }
            $lockedVersion = $lockMatches[0].Groups[1].Value
            if ($lockedVersion -cne $version) {
                throw "Committed Cargo.lock version for '$packageName' is '$lockedVersion' (expected '$version')"
            }
        }
        $expectedManifestVersion = "$($versionMatch.Groups['major'].Value).$($versionMatch.Groups['minor'].Value).$($versionMatch.Groups['patch'].Value).0"
        $manifestMatch = [regex]::Match($manifestText, '<assemblyIdentity\b[^>]*\bversion="([^"]+)"')
        if (-not $manifestMatch.Success -or $manifestMatch.Groups[1].Value -cne $expectedManifestVersion) {
            $foundManifest = if ($manifestMatch.Success) { $manifestMatch.Groups[1].Value } else { '<missing>' }
            throw "Committed assets/lng.manifest assemblyIdentity version '$foundManifest' does not match expected '$expectedManifestVersion' for version $version"
        }

        foreach ($relPath in @($guide, 'THIRD-PARTY-NOTICES.txt')) {
            $gitBytes = Get-GitBlobBytes -GitRepoRoot $repoFull -Commit $ExpectedCommit -RepoPath $relPath
            $archiveBytes = [IO.File]::ReadAllBytes((Join-Path $extractFull $relPath))
            Assert-BytesEqual -ActualBytes $archiveBytes -ExpectedBytes $gitBytes -Label "$relPath (archive vs git ${ExpectedCommit}:${relPath})"
        }
    }

    Write-Output "Verified $zipName (version $version, guide $guide, commit $sourceCommit, sha256 $actualZipHash)"
}
catch {
    $failure = $_
}
finally {
    if ($tempDir -and (Test-Path -LiteralPath $tempDir)) {
        Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
if ($null -ne $failure) {
    [Console]::Error.WriteLine("verify_package.ps1: ERROR: " + $failure.Exception.Message)
    exit 1
}
exit 0
