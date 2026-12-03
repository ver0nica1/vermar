# @vermar.title Volumen: subir
# @vermar.description Sube el volumen del sistema un 10 %
# @vermar.keywords volumen sonido subir mas alto spotify musica
# @vermar.mode silent
. "$PSScriptRoot\lib\volumen.ps1"
Send-VolumeKey 0xAF 5
