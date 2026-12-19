$ErrorActionPreference = "SilentlyContinue"
$progId = "RustyPhotos.Media"

Remove-ItemProperty -Path "HKCU:\Software\RegisteredApplications" -Name "Rusty Photos"
Remove-Item -Path "HKCU:\Software\RustyPhotos" -Recurse -Force
Remove-Item -Path "HKCU:\Software\Classes\$progId" -Recurse -Force
Remove-Item -Path "HKCU:\Software\Classes\Applications\rusty-photos.exe" -Recurse -Force

$exts = @(
    ".png", ".jpg", ".jpeg", ".jfif", ".webp", ".bmp", ".gif", ".ico", ".tif", ".tiff",
    ".tga", ".qoi", ".ppm", ".pgm", ".pbm", ".pnm", ".dds", ".hdr", ".ff",
    ".heic", ".heif", ".avif", ".jxl", ".psd", ".exr", ".svg",
    ".mp4", ".m4v", ".mkv", ".webm", ".mov", ".avi", ".wmv", ".flv", ".mpg", ".mpeg",
    ".3gp", ".3g2", ".ogv", ".ts", ".m2ts", ".mts", ".asf", ".vob"
)
foreach ($ext in $exts) {
    Remove-ItemProperty -Path "HKCU:\Software\Classes\$ext\OpenWithProgids" -Name $progId
}
Write-Output "Unregistered Rusty Photos."
