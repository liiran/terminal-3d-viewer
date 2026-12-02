//! Reading the files a model names: a glTF file's `.bin` buffers and
//! pictures, an OBJ file's `.mtl` material file and its textures.
//!
//! Those names come from inside the model, so whoever made the file chose
//! them. On Windows, merely opening a name like `\\server\share\x.png` (or
//! `//server/share/x.png`) makes the computer connect to that server and
//! send it a fingerprint of the user's password (an NTLM hash), which can be
//! cracked or relayed. Even asking whether such a file exists does that.
//!
//! So a name is checked as plain text before anything touches the disk.
//! Accepted: relative names such as `tex.png`, `textures/tex.png` or
//! `../textures/tex.png`, which can only reach files on the same drive (or
//! the same network share, if the model itself was opened from one).
//! Refused, for example:
//!
//! ```text
//! \\server\share\x.png   //server/share/x.png   a network share
//! C:\Windows\x.png  C:x.png  /x.png  \x.png     absolute or drive paths
//! \\.\CONIN$  \\?\C:\x                          device and raw paths
//! x.bin:hidden                                  a hidden part of a file
//! CON  nul.png  COM1                            names Windows treats as devices
//! file:///x  http://x                           anything with a scheme
//! ```

use std::path::Path;

/// Read the file `name` from `folder`, the model's own folder.
pub fn read(folder: &Path, name: &str) -> Result<Vec<u8>, String> {
    if !is_plain_relative(name) {
        return Err(format!(
            "refusing to open {name:?}: a model may only name files in its own folder or near it, \
             by a relative path such as \"textures/a.png\""
        ));
    }
    std::fs::read(folder.join(name)).map_err(|e| format!("cannot read {name:?}: {e}"))
}

/// True for names made only of ordinary folder and file names, joined by
/// `/` or `\`, with `.` and `..` allowed.
fn is_plain_relative(name: &str) -> bool {
    // A name starting with a separator gives an empty first part, so this
    // also refuses `\\server`, `/x` and `\\?\`.
    !name.is_empty()
        && name.split(['/', '\\']).all(|part| {
            part == "."
                || part == ".."
                || (!part.is_empty()
                    // Windows quietly drops trailing dots and spaces, so
                    // "CON." and "x.png " are not what they seem.
                    && !part.ends_with(['.', ' '])
                    // ':' covers drive letters, schemes and hidden streams.
                    && !part.chars().any(|c| c.is_control() || r#":*?"<>|"#.contains(c))
                    && !is_device_name(part))
        })
}

/// Names that open a device instead of a file on Windows, in any folder and
/// with any extension: `CON`, `nul.txt`, `COM1`...
fn is_device_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = matches!(stem.get(..3), Some("COM" | "LPT"))
        && matches!(&stem[3..], "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}");
    numbered || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_beside_below_and_above_the_model_are_accepted() {
        for name in ["tri.bin", "textures/wood.png", r"textures\wood.png", "./a.bin", "../shared/a.png", "my file 2.jpg", "木.png"] {
            assert!(is_plain_relative(name), "refused {name:?}");
        }
    }

    #[test]
    fn network_absolute_device_and_odd_names_are_refused() {
        for name in [
            "",
            r"\\127.0.0.1\share\x.bin",
            "//127.0.0.1/share/x.bin",
            r"\\?\UNC\127.0.0.1\share\x.bin",
            r"\\.\CONIN$",
            r"\??\C:\x.bin",
            "/Windows/win.ini",
            r"\Windows\win.ini",
            r"C:\Windows\win.ini",
            "C:win.ini",
            "file:////127.0.0.1/share/x.bin",
            "http://127.0.0.1/x.bin",
            "x.bin:hidden",
            "CON",
            "textures/nul.png",
            "com1",
            "LPT\u{b9}.txt",
            "CON .png",
            "x.png.",
            "x.png ",
            "...",
            "a//b.png",
            "a\u{1b}]0;title\u{7}.png",
        ] {
            assert!(!is_plain_relative(name), "accepted {name:?}");
        }
    }

    #[test]
    fn a_refused_name_is_never_looked_up_on_disk() {
        // A folder that does not exist: if the name were looked up, the error
        // would say the file is missing instead of refusing it.
        let err = read(Path::new("no-such-folder"), r"\\127.0.0.1\share\x.bin").unwrap_err();
        assert!(err.starts_with("refusing to open"), "{err}");
    }
}
