use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    time::{Duration, Instant},
};

const REPO: &str = concat!(
    "https://huggingface.co/onnx-community/siglip2-so400m-patch14-384-ONNX/",
    "resolve/8ecf3f2bbb135bec33f4bb721c11479bf6a8a254/"
);

struct Asset {
    name: &'static str,
    bytes: u64,
    sha256: &'static str,
}

const ASSETS: [Asset; 3] = [
    Asset {
        name: "tokenizer.json",
        bytes: 34363039,
        sha256: "cb9140fae3ac5122c972d37adf83e1248471a38147ad76f8215c8872c6fd8322",
    },
    Asset {
        name: "onnx/text_model_quantized.onnx",
        bytes: 711126655,
        sha256: "3423f71ad99e102bf3c389fb0ebafd181faec6dedef9e28ddf17ecc6852e0397",
    },
    Asset {
        name: "onnx/vision_model_quantized.onnx",
        bytes: 434199287,
        sha256: "f078130c78e4666a51ddf2dc00203385a584dce8388782016e16c67ca7dac27d",
    },
];

pub(super) fn prepare(cache: &Path, progress: impl Fn(u8)) -> Result<()> {
    fs::create_dir_all(cache)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(cache.join("download.lock"))?;
    lock.lock()?;
    let agent = ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::WebPki)
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(1800)))
        .build()
        .new_agent();
    let total: u64 = ASSETS.iter().map(|asset| asset.bytes).sum();
    let mut missing = Vec::new();
    let mut done = total;
    for asset in ASSETS {
        let target = cache.join(asset.name.rsplit('/').next().unwrap());
        if file_size(&target) != asset.bytes {
            done -= asset.bytes;
            missing.push((asset, target));
        }
    }
    for (asset, target) in missing {
        let partial = target.with_file_name(format!(
            "{}.part",
            target.file_name().unwrap().to_string_lossy()
        ));
        let url = format!("{REPO}{}?download=true", asset.name);
        let report = |bytes: u64| progress(((done + bytes) * 100 / total).min(100) as u8);
        for attempt in 1..=3 {
            match download(&agent, &url, &partial, &target, &asset, report) {
                Ok(()) => break,
                Err(error) if attempt == 3 => return Err(error).with_context(|| asset.name),
                Err(error) => {
                    eprintln!("SigLIP2 download attempt {attempt}: {error:#}");
                    std::thread::sleep(Duration::from_secs(attempt));
                }
            }
        }
        done += asset.bytes;
    }
    Ok(())
}

fn file_size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |info| info.len())
}

fn download(
    agent: &ureq::Agent,
    url: &str,
    partial: &Path,
    target: &Path,
    asset: &Asset,
    progress: impl Fn(u64),
) -> Result<()> {
    let mut done = file_size(partial);
    if done > asset.bytes {
        fs::remove_file(partial)?;
        done = 0;
    }
    progress(done);
    if done < asset.bytes {
        let mut request = agent.get(url).header("Accept-Encoding", "identity");
        if done > 0 {
            request = request.header("Range", format!("bytes={done}-"));
        }
        let response = request.call()?;
        let mut output = if response.status().as_u16() == 206 {
            let expected = format!("bytes {done}-{}/{}", asset.bytes - 1, asset.bytes);
            ensure!(
                response
                    .headers()
                    .get("Content-Range")
                    .and_then(|v| v.to_str().ok())
                    == Some(&expected),
                "Invalid partial download range"
            );
            OpenOptions::new().create(true).append(true).open(partial)?
        } else {
            ensure!(
                response.status().as_u16() == 200,
                "Unexpected download status"
            );
            done = 0;
            File::create(partial)?
        };
        let mut input = response.into_body().into_reader();
        let mut buffer = vec![0; 256 * 1024];
        let mut reported = Instant::now();
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            ensure!(
                done + count as u64 <= asset.bytes,
                "Unexpected model file size"
            );
            output.write_all(&buffer[..count])?;
            done += count as u64;
            if reported.elapsed() >= Duration::from_millis(200) {
                progress(done);
                reported = Instant::now();
            }
        }
        output.flush()?;
    }
    ensure!(done == asset.bytes, "Incomplete model download");
    let mut digest = Sha256::new();
    io::copy(&mut File::open(partial)?, &mut digest)?;
    if format!("{:x}", digest.finalize()) != asset.sha256 {
        fs::remove_file(partial)?;
        anyhow::bail!("Model checksum mismatch");
    }
    fs::rename(partial, target)?;
    progress(done);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
    };

    #[test]
    fn resumes_a_partial_file_and_verifies_it_before_publishing() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let headers: Vec<_> = BufReader::new(&client)
                .lines()
                .map(std::io::Result::unwrap)
                .take_while(|line| !line.is_empty())
                .collect();
            assert!(
                headers
                    .iter()
                    .any(|line| line.eq_ignore_ascii_case("range: bytes=3-"))
            );
            client.write_all(
                b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-5/6\r\nContent-Length: 3\r\nConnection: close\r\n\r\ndef"
            ).unwrap();
        });
        let directory = tempfile::tempdir().unwrap();
        let part = directory.path().join("model.part");
        let target = directory.path().join("model");
        let asset = Asset {
            name: "model",
            bytes: 6,
            sha256: "bef57ec7f53a6d40beb640a780a639c83bc29ac8a9816f1fc6c5c6dcd93c4721",
        };
        fs::write(&part, b"abc").unwrap();
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .build()
            .new_agent();
        download(&agent, &url, &part, &target, &asset, |_| {}).unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"abcdef");
        assert!(!part.exists());

        fs::remove_file(&target).unwrap();
        fs::write(&part, b"abcxyz").unwrap();
        assert!(download(&agent, &url, &part, &target, &asset, |_| {}).is_err());
        assert!(!part.exists());
        assert!(!target.exists());
    }
}
