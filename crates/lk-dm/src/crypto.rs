use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;

pub fn hex(b: &[u8]) -> String {
    b.iter().fold(String::with_capacity(b.len() * 2), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

pub fn unhex(s: &str) -> Vec<u8> {
    let d: Vec<u8> = s.bytes().filter_map(|c| (c as char).to_digit(16)).map(|d| d as u8).collect();
    d.as_chunks::<2>().0.iter().map(|[a, b]| a << 4 | b).collect()
}

pub fn md5_hex(s: &str) -> String {
    hex(&md5::Md5::digest(s))
}

pub fn sha1_hex(s: &str) -> String {
    hex(&sha1::Sha1::digest(s))
}

pub fn sha256_hex(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

fn hmac(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("cualquier largo vale");
    m.update(msg);
    m.finalize().into_bytes().to_vec()
}

pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let (mut t, mut n) = ([0; 256], 0);
        while n < 256 {
            let (mut c, mut i) = (n as u32, 0);
            while i < 8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
                i += 1;
            }
            t[n] = c;
            n += 1;
        }
        t
    };
    !data.iter().fold(!0u32, |c, b| TABLE[((c ^ u32::from(*b)) & 0xff) as usize] ^ (c >> 8))
}

pub fn decrypt(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if key.len() != 32 || data.len() < 28 {
        return None;
    }
    Aes256Gcm::new_from_slice(key).ok()?.decrypt(Nonce::from_slice(&data[..12]), &data[12..]).ok()
}

pub fn encrypt(key: &[u8; 32], nonce: &[u8; 12], data: &[u8]) -> Option<Vec<u8>> {
    let body = Aes256Gcm::new(key.into()).encrypt(Nonce::from_slice(nonce), data).ok()?;
    Some([&nonce[..], &body].concat())
}

pub fn percent(s: &str) -> String {
    s.bytes().fold(String::with_capacity(s.len()), |mut o, b| {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b as char);
        } else {
            let _ = write!(o, "%{b:02X}");
        }
        o
    })
}

pub struct AwsKeys<'a> {
    pub access: &'a str,
    pub secret: &'a str,
    pub region: &'a str,
    pub service: &'a str,
}

pub fn aws4(keys: &AwsKeys, method: &str, query: &str, headers: &BTreeMap<&str, String>, body: &[u8], now: &str) -> String {
    let names = headers.keys().copied().collect::<Vec<_>>().join(";");
    let lines: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let canonical = format!("{method}\n/\n{query}\n{lines}\n{names}\n{}", sha256_hex(body));
    let day = &now[..8];
    let scope = format!("{day}/{}/{}/aws4_request", keys.region, keys.service);
    let to_sign = format!("AWS4-HMAC-SHA256\n{now}\n{scope}\n{}", sha256_hex(canonical.as_bytes()));
    let first = format!("AWS4{}", keys.secret).into_bytes();
    let key = [day, keys.region, keys.service, "aws4_request"].iter().fold(first, |k, part| hmac(&k, part.as_bytes()));
    format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, Signature={}",
        keys.access,
        hex(&hmac(&key, to_sign.as_bytes()))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_gcm_vectores() {
        let zero = encrypt(&[0; 32], &[0; 12], &[0; 16]).unwrap();
        assert_eq!(hex(&zero[12..]), "cea7403d4d606b6e074ec5d3baf39d18d0d1c8a799996bf0265b98b5d48ab919");
        let key: [u8; 32] = unhex("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308").try_into().unwrap();
        let nonce: [u8; 12] = unhex("cafebabefacedbaddecaf888").try_into().unwrap();
        let plain = unhex(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255",
        );
        let out = encrypt(&key, &nonce, &plain).unwrap();
        assert_eq!(
            hex(&out[12..]),
            "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662898015ad\
             b094dac5d93471bdec1a502270e3cc6c"
        );
        assert_eq!(decrypt(&key, &out).unwrap(), plain);
        let mut bad = out.clone();
        bad[20] ^= 1;
        assert!(decrypt(&key, &bad).is_none() && decrypt(&key[..16], &out).is_none() && decrypt(&key, &out[..27]).is_none());
    }

    #[test]
    fn aws4_vectores() {
        let k =
            AwsKeys { access: "AKIDEXAMPLE", secret: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", region: "us-east-1", service: "service" };
        let now = "20150830T123600Z";
        let h = BTreeMap::from([("host", "example.amazonaws.com".to_owned()), ("x-amz-date", now.to_owned())]);
        let sig = |q: &str| aws4(&k, "GET", q, &h, b"", now);
        assert_eq!(
            sig(""),
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, \
             Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"
        );
        assert!(sig("Param1=value1&Param2=value2").ends_with("b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500"));
    }

    #[test]
    fn varios() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(sha1_hex("abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(percent("a b/ñ~"), "a%20b%2F%C3%B1~");
        assert_eq!(unhex(&hex(&[0, 255, 16])), [0, 255, 16]);
    }
}
