//! Setzt Schriften und Logo in die Seite ein, damit sie aus einer einzigen Datei besteht.

use std::{env, fs, path::Path};

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    b.chunks(3)
        .flat_map(|c| {
            let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
            (0..4).map(move |i| if i <= c.len() { char::from(A[(n >> (18 - 6 * i) & 63) as usize]) } else { '=' })
        })
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=ui");
    let out = env::var("OUT_DIR")?;
    for page in ["index.html", "lies_mich.html"] {
        let mut t = fs::read_to_string(Path::new("ui").join(page))?;
        for (mark, file, kind) in [("@LOGO@", "logo.webp", "image/webp"), ("@GREY@", "grey.webp", "image/webp"), ("@INTER@", "inter.woff2", "font/woff2"), ("@SAIRA@", "saira.woff2", "font/woff2")] {
            t = t.replace(mark, &format!("data:{kind};base64,{}", base64(&fs::read(Path::new("ui").join(file))?)));
        }
        fs::write(Path::new(&out).join(page), &t)?;
        // Die fertige Anleitung holt sich das Bauskript aus diesem Ordner.
        if page == "lies_mich.html" {
            let made = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("target");
            fs::create_dir_all(&made)?;
            fs::write(made.join("Lies mich zuerst.html"), &t)?;
        }
    }
    Ok(())
}
