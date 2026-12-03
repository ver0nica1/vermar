# Scripts extra para Vermar

Comandos listos para usar. Copia los `.ps1` que quieras, **con la carpeta `lib`**, a
`%APPDATA%\vermar\scripts` (en Vermar: comando **Carpeta de scripts**). Aparecen solos en
el launcher, sin reiniciar. Los archivos de `lib\` no son comandos: tienen el código común y
Vermar no lista las subcarpetas.

## Spotify

Ya no son scripts: está integrado en Vermar. Escribe `sp` para ver lo que suena y los
controles, o busca "Spotify:" para los comandos sueltos (ver el README principal). Responde al
instante, sin esperar a PowerShell.

## Traducir

Ya no es un script: está integrado en Vermar. Escribe `tr` (o `traducir`) y el texto, y
la traducción aparece en la lista mientras escribes (ver el README principal).

## Volumen

| Comando | Qué hace |
|---|---|
| Volumen: subir | Sube el volumen general de Windows un 10 % |
| Volumen: bajar | Lo baja un 10 % |
| Volumen: silenciar o activar | Silencia o vuelve a activar el sonido |

Es el volumen de todo Windows, no solo el de Spotify (cambiar solo el de Spotify necesitaría
su API, con cuenta e internet).
