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

use std::io::Read;
use std::path::Path;

/// The largest file a model may name. DamagedHelmet, with all its pictures,
/// is under 4 MB.
const MAX_FILE_BYTES: u64 = 1 << 30;

/// Read the file `name` from `folder`, the model's own folder.
pub fn read(folder: &Path, name: &str) -> Result<Vec<u8>, String> {
    if !is_plain_relative(name) {
        return Err(format!(
            "refusing to open {name:?}: a model may only name files in its own folder or near it, \
             by a relative path such as \"textures/a.png\""
        ));
    }
    read_file(&folder.join(name), MAX_FILE_BYTES).map_err(|e| format!("cannot read {name:?}: {e}"))
}

/// Read an ordinary file of at most `limit` bytes.
///
/// A relative name can still climb to things that are not files: on Linux,
/// `../../dev/zero` never ends, and `../../dev/tty` or a named pipe waits for
/// input forever. So the name is looked up first (which does not wait), and
/// only an ordinary file is opened.
fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let not_a_file = || "it is not an ordinary file".to_string();
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err(not_a_file());
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    // Checked again on the opened file, in case the name changed meanwhile.
    let size = file.metadata().map_err(|e| e.to_string())?;
    if !size.is_file() {
        return Err(not_a_file());
    }
    let too_large = || format!("it is larger than {} MB", limit >> 20);
    if size.len() > limit {
        return Err(too_large());
    }
    // The file may grow while it is read, so the limit is applied here too.
    let mut bytes = Vec::with_capacity(size.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(too_large());
    }
    Ok(bytes)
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
        && matches!(
            &stem[3..],
            "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"
        );
    numbered || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_beside_below_and_above_the_model_are_accepted() {
        for name in [
            "tri.bin",
            "textures/wood.png",
            r"textures\wood.png",
            "./a.bin",
            "../shared/a.png",
            "my file 2.jpg",
            "木.png",
        ] {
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

    #[test]
    fn only_ordinary_files_within_the_size_limit_are_read() {
        let folder = std::env::temp_dir().join(format!("terminal-3d-viewer-linked-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("textures")).unwrap();
        std::fs::write(folder.join("ten.bin"), [7u8; 10]).unwrap();
        let folder_err = read(&folder, "textures");
        let exact = read_file(&folder.join("ten.bin"), 10);
        let over = read_file(&folder.join("ten.bin"), 9);
        std::fs::remove_dir_all(&folder).unwrap();

        assert!(folder_err.unwrap_err().contains("not an ordinary file"));
        assert_eq!(exact.unwrap(), [7u8; 10]);
        // Refused, not cut short to the first 9 bytes.
        assert!(over.unwrap_err().contains("larger than"));
    }

    #[cfg(unix)]
    #[test]
    fn devices_reached_by_climbing_out_of_the_folder_are_refused_without_reading() {
        // /dev/zero never ends; /dev/tty would wait for typing.
        let climb = "../".repeat(40);
        for device in ["dev/zero", "dev/null"] {
            let err = read(&std::env::temp_dir(), &format!("{climb}{device}")).unwrap_err();
            assert!(err.contains("not an ordinary file"), "{device}: {err}");
        }
    }
}
