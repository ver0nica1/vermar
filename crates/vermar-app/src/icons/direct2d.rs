//! Dibuja un emoji con Direct2D + DirectWrite.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1CreateFactory,
    ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::w;

use super::super::pixels::{self, Rgba};

/// Estado Direct2D + DirectWrite reutilizado entre emojis en el hilo secundario.
pub struct Renderer {
    wic: IWICImagingFactory,
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target_px: u32,
    canvas: u32,
    bitmap: Option<IWICBitmap>,
    rt: Option<ID2D1RenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    format: Option<IDWriteTextFormat>,
}

impl Renderer {
    pub fn new() -> Option<Self> {
        // SAFETY: inicialización COM en este proceso worker dedicado.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // SAFETY: fábricas COM estándar de WIC, Direct2D y DirectWrite en hilo con COM iniciado.
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let d2d: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            Some(Self {
                wic,
                d2d,
                dwrite,
                target_px: 0,
                canvas: 0,
                bitmap: None,
                rt: None,
                brush: None,
                format: None,
            })
        }
    }

    fn ensure_size(&mut self, px: u32) -> Option<()> {
        if self.target_px == px && self.rt.is_some() {
            return Some(());
        }
        // Lienzo ligeramente mayor para recortar/centrar sin cortar bordes anchos.
        let canvas = ((px as f32 * 1.35).round() as u32).max(px + 8);
        let font_size = px as f32 * 0.92;
        // SAFETY: creación estándar de WIC bitmap, render target y formato de texto.
        unsafe {
            let bitmap = self
                .wic
                .CreateBitmap(
                    canvas,
                    canvas,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )
                .ok()?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let rt = self.d2d.CreateWicBitmapRenderTarget(&bitmap, &props).ok()?;
            let brush = rt
                .CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    None,
                )
                .ok()?;
            let format = self
                .dwrite
                .CreateTextFormat(
                    w!("Segoe UI Emoji"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    font_size,
                    w!("en-US"),
                )
                .ok()?;
            let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);

            self.target_px = px;
            self.canvas = canvas;
            self.bitmap = Some(bitmap);
            self.rt = Some(rt);
            self.brush = Some(brush);
            self.format = Some(format);
        }
        Some(())
    }

    pub fn render(&mut self, emoji: &str, px: u32) -> Option<Rgba> {
        self.ensure_size(px)?;
        let canvas = self.canvas;
        let rt = self.rt.as_ref()?;
        let brush = self.brush.as_ref()?;
        let format = self.format.as_ref()?;
        let bitmap = self.bitmap.as_ref()?;
        let utf16: Vec<u16> = emoji.encode_utf16().collect();
        let rect = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: canvas as f32,
            bottom: canvas as f32,
        };
        let mut buf = vec![0u8; (canvas * canvas * 4) as usize];
        // SAFETY: dibujamos en el render target propio y copiamos sus píxeles.
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            rt.DrawText(
                &utf16,
                format,
                &rect,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            rt.EndDraw(None, None).ok()?;
            bitmap
                .CopyPixels(std::ptr::null(), canvas * 4, &mut buf)
                .ok()?;
        }
        for p in buf.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        pixels::unpremultiply(&mut buf);
        Some(Rgba {
            width: canvas,
            height: canvas,
            px: buf,
        })
    }
}
