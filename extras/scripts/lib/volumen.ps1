# Teclas de volumen del sistema (no es un comando: está en una subcarpeta).
# Las de volumen no tienen el problema de las de reproducir: siempre cambian
# el volumen general de Windows, sin importar qué se esté reproduciendo.
$ErrorActionPreference = "Stop"
Add-Type -Namespace Vermar -Name Keys -MemberDefinition '[DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, System.UIntPtr extra);'

# Cada pulsación de volumen cambia el 2 %.
function Send-VolumeKey([byte]$key, [int]$times = 1) {
    for ($i = 0; $i -lt $times; $i++) {
        [Vermar.Keys]::keybd_event($key, 0, 1, [UIntPtr]::Zero)   # extendida, abajo
        [Vermar.Keys]::keybd_event($key, 0, 3, [UIntPtr]::Zero)   # extendida, arriba
    }
}
