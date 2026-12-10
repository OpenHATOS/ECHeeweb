//! CPU frames shared by the window and PNG capture.

use std::{fs::File, io, path::Path};

use anyrender::ImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;

pub struct CpuFrame {
    renderer: VelloCpuImageRenderer,
    pixels: Vec<u8>,
    width: u32,
    height: u32,
}

impl CpuFrame {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            renderer: VelloCpuImageRenderer::new(width, height),
            pixels: Vec::new(),
            width,
            height,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
        self.width = width;
        self.height = height;
    }

    pub fn render(
        &mut self,
        draw: impl FnOnce(&mut <VelloCpuImageRenderer as ImageRenderer>::ScenePainter<'_>),
    ) -> &[u8] {
        self.renderer.reset();
        self.renderer.render_to_vec(draw, &mut self.pixels);
        for pixel in self.pixels.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            if (1..255).contains(&alpha) {
                for channel in &mut pixel[..3] {
                    *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        &self.pixels
    }

    pub fn save_png(&self, path: &Path) -> io::Result<()> {
        self.write_png(File::create(path)?)
    }

    pub fn write_png(&self, output: impl io::Write) -> io::Result<()> {
        let mut encoder = png::Encoder::new(output, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&self.pixels)?;
        Ok(())
    }
}
