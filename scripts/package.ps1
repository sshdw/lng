#requires -Version 7.0
# Run after scripts/build.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'target'
$dist = Join-Path $target 'dist'
$work = Join-Path $target ("bundle-" + [guid]::NewGuid().ToString('N'))
$stage = Join-Path $work 'files'
$check = Join-Path $work 'extracted'
$version = (Select-String -Path "$root/Cargo.toml" -Pattern '^version = "(\d+\.\d+\.\d+)"$').Matches.Groups[1].Value
if (!$version) { throw 'Expected an x.y.z package version' }
$guide = if ($version -like '9.*') { 'V9.md' } elseif ($version -eq '8.1.0') { 'V81.md' } else { throw "No release guide configured for version $version" }
$guidePath = Join-Path $root $guide
if (!(Test-Path -LiteralPath $guidePath)) { throw "Missing release guide $guide" }
$name = "LNG-v$version-Windows-x64.zip"
$zip = Join-Path $work $name
$files = [ordered]@{
    'lng.exe' = "$target/release/lng.exe"
    'plugins/LNG/LNG.dll' = "$target/release/examples/lng_npp.dll"
    'THIRD-PARTY-NOTICES.txt' = "$root/THIRD-PARTY-NOTICES.txt"
}
$files.Add($guide, $guidePath)
New-Item -ItemType Directory -Path "$stage/plugins/LNG", $dist -Force | Out-Null
$manifest = foreach ($entry in $files.GetEnumerator()) {
    if ($entry.Key -match '\.(exe|dll)$') {
        $bytes = [IO.File]::ReadAllBytes($entry.Value)
        $strings = [Text.Encoding]::UTF8.GetString($bytes).Replace([string][char]0, '')
        foreach ($prefix in @($HOME, $root)) {
            if ($strings.Contains($prefix, [StringComparison]::OrdinalIgnoreCase) -or
                $strings.Contains($prefix.Replace('\','/'), [StringComparison]::OrdinalIgnoreCase)) {
                throw "Found an absolute build path in $($entry.Key). Use scripts/build.ps1."
            }
        }
    }
    Copy-Item -LiteralPath $entry.Value -Destination (Join-Path $stage $entry.Key)
    "$((Get-FileHash -LiteralPath $entry.Value).Hash.ToLowerInvariant())  $($entry.Key)"
}
$manifest | Set-Content -LiteralPath "$stage/SHA256SUMS" -Encoding ascii
Compress-Archive -Path "$stage/*" -DestinationPath $zip
Expand-Archive -LiteralPath $zip -DestinationPath $check
foreach ($item in @($files.Keys) + 'SHA256SUMS') {
    $hash = (Get-FileHash -LiteralPath (Join-Path $stage $item)).Hash
    if ((Get-FileHash -LiteralPath (Join-Path $check $item)).Hash -ne $hash) {
        throw "Verification failed for $item"
    }
}
Copy-Item -LiteralPath $zip -Destination $dist -Force
"$((Get-FileHash -LiteralPath $zip).Hash.ToLowerInvariant())  $name" |
    Set-Content -LiteralPath "$dist/$name.sha256" -Encoding ascii
Get-Content -LiteralPath "$dist/$name.sha256"
