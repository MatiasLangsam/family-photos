//! The one-time download of the model files. This is the only part of the
//! app that uses the internet, and it only ever downloads: nothing about the
//! user or their photos is sent.

use anyhow::{anyhow, Context, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// A file to fetch, and the model files to take out of it.
struct Download {
    url: &'static str,
    bytes: u64,
    /// (name inside the archive, name we save it as). Empty = the download is the model itself.
    extract: &'static [(&'static str, &'static str)],
    save_as: &'static str,
}

const DOWNLOADS: &[Download] = &[
    Download {
        url: "https://github.com/deepinsight/insightface/releases/download/v0.7/buffalo_l.zip",
        bytes: 288_621_354,
        extract: &[("det_10g.onnx", "det_10g.onnx"), ("w600k_r50.onnx", "w600k_r50.onnx")],
        save_as: "buffalo_l.zip",
    },
    Download {
        url: "https://clip-as-service.s3.us-east-2.amazonaws.com/models-436c69702d61732d53657276696365/onnx/ViT-B-32/visual.onnx",
        bytes: 351_520_836,
        extract: &[],
        save_as: "clip_visual.onnx",
    },
    Download {
        url: "https://clip-as-service.s3.us-east-2.amazonaws.com/models-436c69702d61732d53657276696365/onnx/ViT-B-32/textual.onnx",
        bytes: 254_120_156,
        extract: &[],
        save_as: "clip_textual.onnx",
    },
    Download {
        url: "https://files.pythonhosted.org/packages/py3/r/rapidocr-onnxruntime/rapidocr_onnxruntime-1.2.3-py3-none-any.whl",
        bytes: 12_326_259,
        extract: &[
            ("rapidocr_onnxruntime/models/ch_PP-OCRv3_det_infer.onnx", "ocr_det.onnx"),
            ("rapidocr_onnxruntime/models/ch_PP-OCRv3_rec_infer.onnx", "ocr_rec.onnx"),
        ],
        save_as: "rapidocr.zip",
    },
];

/// Every model file the smart features need, with its exact size in bytes.
pub const MODEL_FILES: &[(&str, u64)] = &[
    ("det_10g.onnx", 16_923_827),
    ("w600k_r50.onnx", 174_383_860),
    ("clip_visual.onnx", 351_520_836),
    ("clip_textual.onnx", 254_120_156),
    ("ocr_det.onnx", 2_432_880),
    ("ocr_rec.onnx", 10_690_752),
];

pub fn total_download_bytes() -> u64 {
    DOWNLOADS.iter().map(|d| d.bytes).sum()
}

fn have(dir: &Path, name: &str, bytes: u64) -> bool {
    std::fs::metadata(dir.join(name)).map(|m| m.is_file() && m.len() == bytes).unwrap_or(false)
}

/// True when every model file is present and complete.
pub fn models_ready(dir: &Path) -> bool {
    MODEL_FILES.iter().all(|(name, bytes)| have(dir, name, *bytes))
}

fn agent() -> Result<ureq::Agent> {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        // Trust what Windows trusts, so antivirus or office network filters do not break the download.
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(std::time::Duration::from_secs(30)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(120)))
        .user_agent("family-photos")
        .build();
    Ok(config.into())
}

/// Downloads one file, carrying on from where an interrupted download stopped.
fn fetch(
    agent: &ureq::Agent,
    item: &Download,
    target: &Path,
    cancel: &AtomicBool,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<()> {
    let part = PathBuf::from(format!("{}.part", target.display()));
    for attempt in 0..5 {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).read(true).open(&part)?;
        let mut have = file.seek(SeekFrom::End(0))?;
        if have > item.bytes {
            file.set_len(0)?;
            have = 0;
        }
        if have < item.bytes {
            let mut request = agent.get(item.url);
            if have > 0 {
                request = request.header("Range", &format!("bytes={have}-"));
            }
            let result = (|| -> Result<()> {
                let response = request.call().map_err(|e| anyhow!("{e}"))?;
                if have > 0 && response.status().as_u16() != 206 {
                    // The server sent the whole file again; start over.
                    file.set_len(0)?;
                    file.seek(SeekFrom::Start(0))?;
                }
                let mut body = response.into_body().into_reader();
                let mut buf = vec![0u8; 1 << 16];
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(anyhow!("cancelled"));
                    }
                    let n = body.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    file.write_all(&buf[..n])?;
                    on_bytes(n as u64);
                }
                Ok(())
            })();
            file.flush()?;
            if cancel.load(Ordering::Relaxed) {
                return Err(anyhow!("cancelled"));
            }
            if let Err(e) = result {
                if attempt == 4 {
                    return Err(e.context("The download kept failing. Check the internet connection and try again."));
                }
                std::thread::sleep(std::time::Duration::from_secs(2 + attempt * 3));
                continue;
            }
        }
        let size = std::fs::metadata(&part)?.len();
        if size == item.bytes {
            std::fs::rename(&part, target)?;
            return Ok(());
        }
        if size > item.bytes || attempt == 4 {
            let _ = std::fs::remove_file(&part);
            return Err(anyhow!("A downloaded file was not the expected size. Try again."));
        }
    }
    Err(anyhow!("The download did not finish. Try again."))
}

fn unpack(archive: &Path, dir: &Path, wanted: &[(&str, &str)]) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?).context("the downloaded archive could not be opened")?;
    for (inside, save_as) in wanted {
        let mut entry = zip.by_name(inside).with_context(|| format!("{inside} is missing from the download"))?;
        let tmp = dir.join(format!("{save_as}.part"));
        let mut out = File::create(&tmp)?;
        std::io::copy(&mut entry, &mut out)?;
        out.flush()?;
        std::fs::rename(&tmp, dir.join(save_as))?;
    }
    Ok(())
}

/// Makes sure every model file is in `dir`, downloading what is missing.
/// `on` is told (bytes so far, bytes in total).
pub fn download_models(dir: &Path, cancel: &AtomicBool, on: &(dyn Fn(u64, u64) + Sync)) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let size_of = |name: &str| MODEL_FILES.iter().find(|(n, _)| *n == name).map(|(_, b)| *b).unwrap_or(0);
    let needed: Vec<&Download> = DOWNLOADS
        .iter()
        .filter(|d| {
            if d.extract.is_empty() {
                !have(dir, d.save_as, d.bytes)
            } else {
                !d.extract.iter().all(|(_, name)| have(dir, name, size_of(name)))
            }
        })
        .collect();
    let total: u64 = needed.iter().map(|d| d.bytes).sum();
    let mut done = 0u64;
    on(0, total);
    let agent = agent()?;
    for item in needed {
        let target = dir.join(item.save_as);
        let already = std::fs::metadata(format!("{}.part", target.display())).map(|m| m.len()).unwrap_or(0);
        done += already.min(item.bytes);
        on(done, total);
        fetch(&agent, item, &target, cancel, &mut |n| {
            done += n;
            on(done.min(total), total);
        })?;
        if !item.extract.is_empty() {
            unpack(&target, dir, item.extract)?;
            let _ = std::fs::remove_file(&target);
        }
    }
    if !models_ready(dir) {
        return Err(anyhow!("Some model files are still missing after the download. Try again."));
    }
    Ok(())
}
