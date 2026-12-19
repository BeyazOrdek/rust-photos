$ErrorActionPreference = "Stop"

$exe = Join-Path $PSScriptRoot "target\release\rusty-photos.exe"
if (-not (Test-Path $exe)) {
    throw "rusty-photos.exe not found at: $exe"
}
$exe = (Resolve-Path $exe).Path

$extensions = @(
    ".png", ".jpg", ".jpeg", ".jfif", ".webp", ".bmp", ".gif", ".ico", ".tif", ".tiff",
    ".tga", ".qoi", ".ppm", ".pgm", ".pbm", ".pnm", ".dds", ".hdr", ".ff",
    ".heic", ".heif", ".avif", ".jxl", ".psd", ".exr", ".svg",
    ".mp4", ".m4v", ".mkv", ".webm", ".mov", ".avi", ".wmv", ".flv", ".mpg", ".mpeg",
    ".3gp", ".3g2", ".ogv", ".ts", ".m2ts", ".mts", ".asf", ".vob"
)

# Register application ProgID
$progId = "RustyPhotos.Media"
$progKey = "HKCU:\Software\Classes\$progId"
New-Item -Path "$progKey\shell\open\command" -Force | Out-Null
New-Item -Path "$progKey\DefaultIcon" -Force | Out-Null
Set-ItemProperty -Path $progKey -Name "(Default)" -Value "Rusty Photos Media"
Set-ItemProperty -Path $progKey -Name "FriendlyTypeName" -Value "Rusty Photos Media"
Set-ItemProperty -Path "$progKey\DefaultIcon" -Name "(Default)" -Value "`"$exe`",0"
Set-ItemProperty -Path "$progKey\shell\open\command" -Name "(Default)" -Value "`"$exe`" `"%1`""

# Register Applications entry for Open With
$appKey = "HKCU:\Software\Classes\Applications\rusty-photos.exe"
New-Item -Path "$appKey\shell\open\command" -Force | Out-Null
New-Item -Path "$appKey\SupportedTypes" -Force | Out-Null
Set-ItemProperty -Path $appKey -Name "FriendlyAppName" -Value "Rusty Photos"
Set-ItemProperty -Path "$appKey\shell\open\command" -Name "(Default)" -Value "`"$exe`" `"%1`""

# Register Default Apps Capabilities
$capKey = "HKCU:\Software\RustyPhotos\Capabilities"
New-Item -Path "$capKey\FileAssociations" -Force | Out-Null
Set-ItemProperty -Path $capKey -Name "ApplicationName" -Value "Rusty Photos"
Set-ItemProperty -Path $capKey -Name "ApplicationDescription" -Value "Ultra fast Rust photo and video viewer"

New-Item -Path "HKCU:\Software\RegisteredApplications" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\RegisteredApplications" -Name "Rusty Photos" -Value "Software\RustyPhotos\Capabilities"

foreach ($ext in $extensions) {
    # OpenWithProgids
    $owp = "HKCU:\Software\Classes\$ext\OpenWithProgids"
    New-Item -Path $owp -Force | Out-Null
    New-ItemProperty -Path $owp -Name $progId -PropertyType String -Value "" -Force | Out-Null

    # SupportedTypes
    Set-ItemProperty -Path "$appKey\SupportedTypes" -Name $ext -Value ""

    # Capabilities FileAssociations
    Set-ItemProperty -Path "$capKey\FileAssociations" -Name $ext -Value $progId
}

Write-Output "Registered $($extensions.Count) photo & video extensions for Rusty Photos ($exe)."
