//! A handwritten signature taken off a photograph on a phone and sent to this computer, kept to be copied or saved as
//! a picture for other programs. One is kept at a time, in `.phone/signature` under the data root.
use anyhow::{Result, bail};
use std::path::Path;

/// How much of each pixel the ink covers. No photo metadata, file name or image decoder crosses the link.
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
}

impl Signature {
    pub fn new(width: u64, height: u64, alpha: &[u8]) -> Result<Self> {
        if !(1..=640).contains(&width) || !(1..=360).contains(&height) || width * height != alpha.len() as u64 || !alpha.iter().any(|&a| a > 0) {
            bail!("签名为空或尺寸不对，请重新扫描。")
        }
        Ok(Self { width: width as u32, height: height as u32, alpha: alpha.to_vec() })
    }

    pub fn size(&self) -> (u32, u32) { (self.width, self.height) }

    /// Black ink on nothing, RGBA from the top left.
    pub fn pixels(&self) -> Vec<u8> { self.alpha.iter().flat_map(|&a| [0, 0, 0, a]).collect() }

    pub fn save(&self, root: &Path) -> Result<()> {
        let folder = root.join(".phone");
        std::fs::create_dir_all(&folder)?;
        let path = folder.join(crate::serve::new_token()?);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&path)?;
        let result = (|| -> Result<()> {
            use std::io::Write;
            file.write_all(&self.width.to_be_bytes())?;
            file.write_all(&self.height.to_be_bytes())?;
            file.write_all(&self.alpha)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&path, folder.join("signature"))?;
            Ok(())
        })();
        if result.is_err() { let _ = std::fs::remove_file(path); }
        result
    }

    pub fn load(root: &Path) -> Result<Self> {
        let bytes = std::fs::read(root.join(".phone/signature"))?;
        if bytes.len() < 8 { bail!("签名不完整。") }
        Self::new(u32::from_be_bytes(bytes[..4].try_into()?).into(), u32::from_be_bytes(bytes[4..8].try_into()?).into(), &bytes[8..])
    }

    pub fn remove(root: &Path) -> Result<()> { Ok(std::fs::remove_file(root.join(".phone/signature"))?) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_is_bounded_and_the_next_one_takes_its_place() {
        assert!(Signature::new(u64::MAX, 2, &[1]).is_err());
        assert!(Signature::new(1, 1, &[0]).is_err());
        assert!(Signature::new(640, 360, &[1]).is_err());
        let root = std::env::temp_dir().join(crate::serve::new_token().unwrap());
        assert!(Signature::load(&root).is_err());
        Signature::new(2, 1, &[255, 0]).unwrap().save(&root).unwrap();
        let next = Signature::new(1, 2, &[7, 9]).unwrap();
        next.save(&root).unwrap();
        assert_eq!(Signature::load(&root).unwrap(), next);
        assert_eq!(next.pixels(), [0, 0, 0, 7, 0, 0, 0, 9]);
        Signature::remove(&root).unwrap();
        assert!(Signature::load(&root).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
