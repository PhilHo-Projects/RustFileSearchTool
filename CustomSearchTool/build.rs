//! Embeds the custom application icon and version metadata into Windows executables.

#[cfg(windows)]
mod icon_bitmap {
    include!("src/icon_bitmap.rs");
}

fn main() {
    println!("cargo:rerun-if-changed=src/icon_bitmap.rs");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    embed_windows_icon();
}

#[cfg(windows)]
fn embed_windows_icon() {
    use std::env;
    use std::fs;
    use std::path::PathBuf;

    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let ico_path = PathBuf::from(out_dir).join("app.ico");
    let ico_bytes = encode_ico_32bpp(icon_bitmap::ICON_SIZE, &icon_bitmap::render_rgba());
    if fs::write(&ico_path, ico_bytes).is_err() {
        return;
    }

    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(&ico_path.to_string_lossy())
        .set("ProductName", "Custom File Search Tool")
        .set(
            "FileDescription",
            "Fast indexed filename search for Windows",
        );
    let _ = resource.compile();
}

#[cfg(windows)]
fn encode_ico_32bpp(size: u32, rgba: &[u8]) -> Vec<u8> {
    let width = size as usize;
    let height = size as usize;
    let xor_bytes = width * height * 4;
    let and_row_bytes = (width.div_ceil(32)) * 4;
    let and_bytes = and_row_bytes * height;
    let dib_size = 40 + xor_bytes + and_bytes;

    let mut out = Vec::with_capacity(6 + 16 + dib_size);
    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY
    out.push(if size >= 256 { 0 } else { size as u8 });
    out.push(if size >= 256 { 0 } else { size as u8 });
    out.push(0); // color count
    out.push(0); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp
    out.extend_from_slice(&(dib_size as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes()); // offset

    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // XOR + AND mask height
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(xor_bytes as u32).to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    // Bottom-up BGRA pixel rows
    for y in (0..height).rev() {
        for x in 0..width {
            let idx = (y * width + x) * 4;
            out.push(rgba[idx + 2]);
            out.push(rgba[idx + 1]);
            out.push(rgba[idx]);
            out.push(rgba[idx + 3]);
        }
    }

    // AND mask (all 0s; alpha channel controls transparency)
    out.resize(out.len() + and_bytes, 0);
    out
}
