# Arma los archivos de una release en dist/ (ignorada por git), con sus SHA-256.
#
#   ./scripts/empaquetar.ps1            tests, APK, .exe y paquete
#   ./scripts/empaquetar.ps1 -SinTests  solo compila y empaqueta
#
# Necesita Rust, Python 3,JDK 17 y el SDK de Android. La firma del APK la lee Gradle de
# android/keystore.properties (no se versiona): sin ese archivo el paquete sale sin firmar y se avisa.
param([switch]$SinTests)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$pc = Join-Path $root 'pc-rust'
$android = Join-Path $root 'android'
$dist = Join-Path $root 'dist'
$jdk17 = 'C:\Program Files\Microsoft\jdk-17.0.20.101-hotspot'
if (Test-Path $jdk17) { $env:JAVA_HOME = $jdk17 }

function Invoke-Step([string]$dir, [string]$exe, [string[]]$arguments) {
    Write-Host "> $exe $($arguments -join ' ')"
    Push-Location $dir
    try {
        & $exe @arguments
        if ($LASTEXITCODE -ne 0) { throw "Falló: $exe $($arguments -join ' ') (código $LASTEXITCODE)" }
    } finally { Pop-Location }
}

$cargoToml = Get-Content (Join-Path $pc 'Cargo.toml') -Raw -Encoding UTF8
$version = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if (-not $version) { throw 'No encontré la versión en pc-rust/Cargo.toml' }
Write-Host "Mic Relay $version"

# Esa variable hace que el actualizador baje de otro lado: es solo para pruebas
if ($env:MICRELAY_TEST_DOWNLOADS) { throw 'MICRELAY_TEST_DOWNLOADS está definida: el .exe no buscaría las versiones en GitHub' }

$gradlew = Join-Path $android $(if ($env:OS -eq 'Windows_NT') { 'gradlew.bat' } else { 'gradlew' })
# Sin restos de compilaciones anteriores: un APK firmado viejo se colaría en el paquete
$apkDir = Join-Path $android 'app\build\outputs\apk\release'
if (Test-Path $apkDir) { Remove-Item $apkDir -Recurse -Force }
$gradleTasks = @('--no-daemon', '--console=plain')
if (-not $SinTests) { $gradleTasks += 'testDebugUnitTest', 'lintDebug' }
Invoke-Step $android $gradlew ($gradleTasks + 'assembleRelease')

$signedApk = Join-Path $apkDir 'app-release.apk'
$signed = Test-Path $signedApk
$apk = if ($signed) { $signedApk } else { Join-Path $apkDir 'app-release-unsigned.apk' }
$meta = Get-Content (Join-Path $apkDir 'output-metadata.json') -Raw | ConvertFrom-Json
$apkVersion = $meta.elements[0].versionName
if ($apkVersion -ne $version) { throw "El APK salió con la versión $apkVersion y no $version" }

if (-not $SinTests) {
    Invoke-Step $pc 'cargo' @('test', '--locked')
    Invoke-Step $pc 'cargo' @('clippy', '--locked', '--all-targets', '--', '-D', 'warnings')
}
# El .exe solo acepta el APK de su misma versión: lleva la suma y, si la copia de al lado es otra, baja la buena
if ($signed) { $env:MICRELAY_APK_SHA256 = (Get-FileHash $signedApk -Algorithm SHA256).Hash.ToLower() }
# Sin rutas de este equipo (llevan el nombre de usuario) dentro del .exe. Por `--config` se suman a
# los rustflags de .cargo/config.toml; la variable RUSTFLAGS los reemplazaría.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$remap = "build.rustflags=['--remap-path-prefix=$cargoHome=cargo', '--remap-path-prefix=$root=mic-relay']"
try { Invoke-Step $pc 'cargo' @('build', '--release', '--locked', '--config', $remap) }
finally { Remove-Item Env:MICRELAY_APK_SHA256 -ErrorAction SilentlyContinue }

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $pc 'target' }
$exe = Join-Path $targetDir 'release\mic_relay.exe'
$exeText = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($exe))
foreach ($private in @($env:USERPROFILE, $root)) {
    if ($exeText.IndexOf($private, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
        throw "El .exe contiene rutas de este equipo ($private)"
    }
}

if ($exeText.IndexOf('https://github.com/TizianoBertinetti/mic-relay/releases/download') -lt 0) {
    throw 'El .exe no trae la dirección de descargas de GitHub'
}

New-Item -ItemType Directory -Force $dist | Out-Null
Get-ChildItem $dist -Filter 'MicRelay-*' | Remove-Item -Recurse -Force
$stage = Join-Path $dist "MicRelay-$version"
New-Item -ItemType Directory -Force $stage | Out-Null

$deps = Join-Path $dist 'dependencias-android.tmp'
Push-Location $android
try {
    & $gradlew --no-daemon -q --console=plain app:dependencies --configuration releaseRuntimeClasspath |
        Set-Content $deps -Encoding UTF8
    if ($LASTEXITCODE -ne 0) { throw 'Gradle no pudo listar las dependencias' }
} finally { Pop-Location }
$notices = Join-Path $dist 'AVISOS_DE_TERCEROS.txt'
Invoke-Step $root 'python' @('-I', (Join-Path $PSScriptRoot 'avisos.py'), $notices, $deps)
Remove-Item $deps

Copy-Item $exe, (Join-Path $root 'LICENSE'), $notices, (Join-Path $root 'POLITICA_DE_PRIVACIDAD.md') $stage
# El actualizador lo busca con este nombre. Uno sin firmar no se puede instalar: no va
if ($signed) { Copy-Item $signedApk (Join-Path $stage 'MicRelay.apk') }
$zipName = "MicRelay-$version-windows-x64$(if (-not $signed) { '-SIN-APK' }).zip"
Compress-Archive -Path $stage -DestinationPath (Join-Path $dist $zipName) -Force
Remove-Item $stage -Recurse -Force
$apkName = if ($signed) { "MicRelay-$version.apk" } else { "MicRelay-$version-SIN-FIRMAR.apk" }
Copy-Item $apk (Join-Path $dist $apkName)

$files = @($zipName, $apkName, 'AVISOS_DE_TERCEROS.txt')
$sums = foreach ($name in $files) {
    '{0}  {1}' -f (Get-FileHash (Join-Path $dist $name) -Algorithm SHA256).Hash.ToLower(), $name
}
# Sin BOM y con fin de línea LF, para que `sha256sum -c` lo lea
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS.txt'), (($sums -join "`n") + "`n"))

Write-Host "`nPaquete en ${dist}:"
$sums | ForEach-Object { Write-Host "  $_" }
if (-not $signed) {
    Write-Warning 'SIN FIRMAR: falta android/keystore.properties. El APK no se puede instalar y el .zip no lo trae. No publiques estos archivos así.'
}
Write-Warning 'El .exe no tiene firma de código (Authenticode): Windows SmartScreen va a advertir.'
