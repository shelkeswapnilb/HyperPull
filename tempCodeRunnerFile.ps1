param(
    [string]$Repo   = "shelkeswapnilb/HyperPull",
    [string]$Tag    = "v12.0.0",
    [string]$OutDir = "E:\Code Repo\Projects\HyperPull\dist\release_v12.0.0",
    [int]$PollTimeoutSec = 120
)

$ErrorActionPreference = "Stop"

# 1. Verify gh CLI is installed and authenticated
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
    Write-Host "[ERROR] GitHub CLI (gh) is not installed or not on PATH." -ForegroundColor Red
    exit 1
}

gh auth status 2>$null | Out-Null
if ($LASTEXITCODE -ne 0) {
    Write-Host "[ERROR] gh CLI is not authenticated. Run: gh auth login" -ForegroundColor Red
    exit 1
}

Write-Host "[INFO] Looking for GitHub Actions run for $Repo ($Tag)..." -ForegroundColor Cyan

# 2. Poll until the tag-triggered workflow run appears
$run = $null
$deadline = (Get-Date).AddSeconds($PollTimeoutSec)

while ((Get-Date) -lt $deadline) {
    $rawJson = gh run list --repo $Repo --limit 15 --json databaseId,headBranch,event,status,conclusion,workflowName,createdAt
    if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($rawJson)) {
        $runs = @($rawJson | ConvertFrom-Json)
        $run = $runs | Where-Object { $_.headBranch -eq $Tag } | Select-Object -First 1
        if ($null -ne $run) {
            break
        }
    }
    Start-Sleep -Seconds 5
}

if ($null -eq $run) {
    Write-Host "[ERROR] Timed out waiting for a workflow run on tag '$Tag'." -ForegroundColor Red
    Write-Host "        Confirm the tag was pushed: git push origin $Tag" -ForegroundColor Yellow
    exit 1
}

$runId = $run.databaseId
Write-Host ("[INFO] Found run #{0} ({1}) - Status: {2}" -f $runId, $run.workflowName, $run.status) -ForegroundColor Green

# 3. Stream live workflow status until completion
gh run watch $runId --repo $Repo --exit-status
if ($LASTEXITCODE -ne 0) {
    Write-Host "`n[FAIL] Build run #$runId failed. Fetching failed step logs..." -ForegroundColor Red
    gh run view $runId --repo $Repo --log-failed
    exit 1
}

Write-Host "`n[OK] Workflow run #$runId succeeded. Waiting for Release '$Tag' assets..." -ForegroundColor Green

# 4. Wait briefly for GitHub Release API propagation
$releaseReady = $false
for ($i = 0; $i -lt 12; $i++) {
    $relJson = gh release view $Tag --repo $Repo --json tagName,assets 2>$null
    if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($relJson)) {
        $rel = $relJson | ConvertFrom-Json
        if ($null -ne $rel.assets -and @($rel.assets).Count -gt 0) {
            $releaseReady = $true
            break
        }
    }
    Start-Sleep -Seconds 5
}

if (-not $releaseReady) {
    Write-Host "[ERROR] Release '$Tag' was not found or has no assets yet." -ForegroundColor Red
    exit 1
}

# 5. Download all published release artifacts
if (-not (Test-Path -LiteralPath $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
}

Write-Host "[INFO] Downloading release artifacts to: $OutDir" -ForegroundColor Cyan
gh release download $Tag --repo $Repo --dir $OutDir --clobber
if ($LASTEXITCODE -ne 0) {
    Write-Host "[ERROR] Failed to download release artifacts." -ForegroundColor Red
    exit 1
}

# 6. Verify downloaded files and generate SHA256SUMS.txt
$files = Get-ChildItem -LiteralPath $OutDir -File | Where-Object { $_.Name -ne "SHA256SUMS.txt" }
$sumLines = New-Object System.Collections.Generic.List[string]

Write-Host "`n[OK] Downloaded Release Artifacts ($Tag):" -ForegroundColor Green
foreach ($f in $files) {
    $hash = (Get-FileHash -LiteralPath $f.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $sizeMb = [Math]::Round($f.Length / 1MB, 2)
    $sumLines.Add(("{0}  {1}" -f $hash, $f.Name))
    Write-Host ("  - {0,-44} {1,8:N2} MB  SHA256: {2}..." -f $f.Name, $sizeMb, $hash.Substring(0, 16))
}

$sumsPath = Join-Path -Path $OutDir -ChildPath "SHA256SUMS.txt"
[System.IO.File]::WriteAllLines($sumsPath, $sumLines, (New-Object System.Text.UTF8Encoding($false)))
Write-Host "`n[DONE] Checksums saved to: $sumsPath" -ForegroundColor Green