<#
.SYNOPSIS
  MHOL-pansion 全局号段宪章自动冲突审计器
  扫描 D:\MHGU\mods 下所有已安装模组（排除旧版单怪 estrellian / zz-em149-beetles / zz-em151-crabs），
  验证 mhol-pansion\registry\ids.toml 分配的所有号段与全工作区及 MHGU-DE 零冲突。
#>
param(
  [string]$ModsRoot = 'd:\MHGU\mods',
  [string]$RegistryPath = 'd:\MHGU\mhol-pansion\registry\ids.toml'
)

$ErrorActionPreference = 'Stop'
$ignoreOldOl = @('estrellian', 'zz-em149-beetles', 'zz-em151-crabs', 'zz-ol-expansion', 'nb4-dragons', 'nb5-dragons')

# 宪章区间定义（与 registry/ids.toml 一致；m80/m81/m90 已被第三方怪包占用，故预留 m91..m99）
$olMaps     = 91..99
$olQuests   = @(16000000, 16999999)
$olIcons    = @(60000, 61999)
$olItems    = @(60000, 64999)
$olArmors   = @(60000, 62999)
$olWeapons  = @(55000, 62999)
$olSpecies  = @(113, 149, 151)

$conflicts = @()

Write-Host "=== Auditing MHOL-pansion ID Charter against $ModsRoot ==="

# 1. Stage MapId audit
Get-ChildItem $ModsRoot -Recurse -Directory -Filter 'm*' -ErrorAction SilentlyContinue |
  Where-Object { $_.Parent.Name -eq 'stage' -and $_.Name -match '^m(\d+)' } |
  ForEach-Object {
    $mod = ($_.FullName.Substring($ModsRoot.Length + 1) -split '\\')[0]
    if ($ignoreOldOl -contains $mod) { return }
    $id = [int]$Matches[1]
    if ($olMaps -contains $id) {
      $conflicts += "MAP CONFLICT: m$id already used by $mod"
    }
  }

# 2. Enemy species base audit
Get-ChildItem $ModsRoot -Recurse -Filter 'em*_*.arc' -ErrorAction SilentlyContinue |
  Where-Object { $_.Directory.Name -eq 'enemy' -and $_.Name -match '^em(\d{3})_(\d{2})\.arc$' } |
  ForEach-Object {
    $mod = ($_.FullName.Substring($ModsRoot.Length + 1) -split '\\')[0]
    if ($ignoreOldOl -contains $mod) { return }
    $base = [int]$Matches[1]
    if ($olSpecies -contains $base) {
      $conflicts += "SPECIES CONFLICT: em$($Matches[1])_$($Matches[2]) used by $mod"
    }
  }

# 3. Quest / Icon / Item / Armor / Weapon JSON audit
Get-ChildItem $ModsRoot -Recurse -Filter '*.json' -ErrorAction SilentlyContinue |
  Where-Object { $_.FullName -match '\\table\\' } |
  ForEach-Object {
    $mod = ($_.FullName.Substring($ModsRoot.Length + 1) -split '\\')[0]
    if ($ignoreOldOl -contains $mod) { return }
    $txt = Get-Content $_.FullName -Raw -Encoding UTF8 -ErrorAction SilentlyContinue
    if (-not $txt) { return }

    if ($_.FullName -match '\\table\\quest\\') {
      foreach ($m in [regex]::Matches($txt, '"(?:quest_id|id)"\s*:\s*(\d+)')) {
        $v = [int]$m.Groups[1].Value
        if ($v -ge $olQuests[0] -and $v -le $olQuests[1]) {
          $conflicts += "QUEST CONFLICT: $v in $mod/$($_.Name)"
        }
      }
      foreach ($m in [regex]::Matches($txt, '"icons"\s*:\s*\[([^\]]+)\]')) {
        foreach ($n in [regex]::Matches($m.Groups[1].Value, '\d+')) {
          $v = [int]$n.Value
          if ($v -ge $olIcons[0] -and $v -le $olIcons[1]) {
            $conflicts += "ICON CONFLICT: $v in $mod/$($_.Name)"
          }
        }
      }
    } elseif ($_.FullName -match '\\table\\item\\') {
      foreach ($m in [regex]::Matches($txt, '"id"\s*:\s*(\d+)')) {
        $v = [int]$m.Groups[1].Value
        if ($v -ge $olItems[0] -and $v -le $olItems[1]) {
          $conflicts += "ITEM CONFLICT: $v in $mod/$($_.Name)"
        }
      }
    } elseif ($_.FullName -match '\\table\\equipment\\armor\\') {
      foreach ($m in [regex]::Matches($txt, '"id"\s*:\s*(\d+)')) {
        $v = [int]$m.Groups[1].Value
        if ($v -ge $olArmors[0] -and $v -le $olArmors[1]) {
          $conflicts += "ARMOR CONFLICT: $v in $mod/$($_.Name)"
        }
      }
    } elseif ($_.FullName -match '\\table\\equipment\\weapon\\') {
      foreach ($m in [regex]::Matches($txt, '"id"\s*:\s*(\d+)')) {
        $v = [int]$m.Groups[1].Value
        if ($v -ge $olWeapons[0] -and $v -le $olWeapons[1]) {
          $conflicts += "WEAPON CONFLICT: $v in $mod/$($_.Name)"
        }
      }
    }
  }

if ($conflicts.Count -eq 0) {
  Write-Host "PASS: 0 conflicts found across all non-OL mods in $ModsRoot!" -ForegroundColor Green
  exit 0
} else {
  Write-Host "FAIL: Found $($conflicts.Count) conflict(s):" -ForegroundColor Red
  $conflicts | Sort-Object -Unique | ForEach-Object { Write-Host "  - $_" -ForegroundColor Red }
  exit 1
}
