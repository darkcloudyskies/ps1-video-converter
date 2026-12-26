use crate::ExportError;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

pub fn write_rgb24_png(
    path: impl AsRef<Path>,
    width: u32,
    height: u32,
    rgb24: &[u8],
) -> Result<(), ExportError> {
    write_png_inner(path, width, height, png::BitDepth::Eight, rgb24)
}

pub fn write_rgb48_png(
    path: impl AsRef<Path>,
    width: u32,
    height: u32,
    rgb48_be: &[u8],
) -> Result<(), ExportError> {
    write_png_inner(path, width, height, png::BitDepth::Sixteen, rgb48_be)
}

fn write_png_inner(
    path: impl AsRef<Path>,
    width: u32,
    height: u32,
    depth: png::BitDepth,
    data: &[u8],
) -> Result<(), ExportError> {
    if let Some(parent) = path.as_ref().parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let file = File::create(path)?;
    let buf = BufWriter::new(file);
    let mut encoder = png::Encoder::new(buf, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(depth);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(data)?;
    writer.finish()?;
    Ok(())
}
