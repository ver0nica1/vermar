<div align="center">

<img src="crates/vermar-app/assets/logo.png" width="96" alt="Logo de Vermar">

# Vermar

[English](README.md) · Español

Un buscador rápido para Windows: aprietas una tecla, escribes y listo.

**Descargar:** [Windows](https://github.com/ver0nica1/vermar/releases/download/v0.2.1/Vermar-Setup-0.2.1.exe)


<img src="docs/vermar.es.gif" width="760" alt="Vermar en uso: convertir moneda, buscar emojis, ver logos y abrir la Tienda">

</div>

## Qué hace

- **Abre** apps, archivos, proyectos y páginas de Configuración.
- **Calcula** y convierte unidades y monedas.
- **Guarda** lo que copias, tus notas y tus textos frecuentes.
- **Traduce** lo que escribes o seleccionas.
- **Busca** emojis, colores, logos y fuentes.
- **Controla** Spotify y entra a tus reuniones de Zoom.
- **Crece** con la Tienda: más herramientas y extensiones de Raycast.

## Comparado con Raycast

| | Vermar | Raycast |
|---|---|---|
| Memoria en reposo | **25 MB** | 395 MB |
| Espacio en disco | **49 MB** | 562 MB |
| Procesos abiertos | **1** | 10 |
| Precio | Gratis | Gratis, con plan Pro de pago |
| Extensiones de Raycast | Sí, las que son para Windows (algunas todavía no) | Sí, todas las que son para Windows |

<sub>Medido en diciembre de 2026 en el mismo PC con Windows 11, los dos en segundo plano y sin
extensiones abiertas en Vermar. Raycast 2.18.1. Para usar extensiones, Vermar necesita Node.js, que se instala
aparte; Raycast ya lo trae. La memoria cambia según el uso.</sub>

## Instalar

1. Descarga [Vermar para Windows](https://github.com/ver0nica1/vermar/releases/download/v0.2.1/Vermar-Setup-0.2.1.exe) (Windows 10 u 11, 64 bits).
2. Ábrelo y haz clic en **Instalar**. No pide permisos de administrador.
3. Presiona la tecla `Win` y empieza a escribir.

Si Windows muestra «Windows protegió su PC», elige **Más información → Ejecutar de todas formas**:
sale porque el instalador no está firmado.

Para usar extensiones de Raycast, instala también [Node.js](https://nodejs.org).

## Atajos

| Tecla | Acción |
|---|---|
| `Win` | Abrir o cerrar Vermar |
| `Enter` | Abrir lo elegido |
| `Ctrl+K` | Ver más acciones |
| `Borrar` | Volver atrás |
| `Ctrl+,` | Ajustes |

Todo lo demás, también cómo compilarlo, está en la [guía completa](docs/guia.md).

## Créditos

Vermar es una alternativa ligera a Raycast para Windows. Tiene sus propias herramientas y también se
conecta con las extensiones de Raycast. No está afiliado a Raycast.

## Licencia

El código de Vermar tiene licencia [MIT](LICENSE). El instalador se comparte con la GPL 3, porque usa
[Slint](https://slint.dev). Más en [Licencias de otros proyectos](LICENCIAS.txt).
