# @vermar.title Volumen: bajar
# @vermar.description Baja el volumen del sistema un 10 %
# @vermar.keywords volumen sonido bajar menos bajito spotify musica
# @vermar.mode silent
. "$PSScriptRoot\lib\volumen.ps1"
Send-VolumeKey 0xAE 5
