# @vermar.title Volumen: silenciar o activar
# @vermar.description Silencia el sonido del sistema o lo vuelve a activar
# @vermar.keywords volumen sonido mute silencio callar spotify musica
# @vermar.mode silent
. "$PSScriptRoot\lib\volumen.ps1"
Send-VolumeKey 0xAD
