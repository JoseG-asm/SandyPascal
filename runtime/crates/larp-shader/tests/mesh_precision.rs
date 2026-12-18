//! Offline regression against recorded mesh containers. Supply LARP_MESH_TEST_CATALOG
//! and DXC (absolute path to dxc.exe). No game or persistent shader cache required.
use larp_shader::emit::{translate_mesh_expansion, translate_mesh_expansion_depth_only};
use std::{env, fs, path::PathBuf, process::Command};

#[test]
#[ignore = "requires recorded shader catalog and DXC"]
fn expanded_position_math_has_no_fast_flags() {
    let catalog = PathBuf::from(env::var_os("LARP_MESH_TEST_CATALOG").unwrap());
    let dxc = env::var_os("DXC").unwrap();
    let data = fs::read(catalog.join("created-shaders.bin")).unwrap();
    assert_eq!(&data[..8], b"VICPSHD1");
    let mut records = &data[8..];
    let word = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
    let mut pairs = 0;
    let mut arithmetic = 0;
    let mut fast = 0;
    let file = env::temp_dir().join(format!("mesh-precision-{}.dxil", std::process::id()));
    while !records.is_empty() && pairs < 12 {
        let (c, rest) = records[4..].split_at(word(records));
        records = rest;
        // DXIL program version, high 16 bits = shader kind (13 = mesh).
        if !c[32..].chunks_exact(4).take(word(&c[28..])).any(|offset| {
            let part = &c[word(offset)..];
            &part[..4] == b"DXIL" && word(&part[8..]) >> 16 == 13
        }) {
            continue;
        }
        let Ok(full) = translate_mesh_expansion(c) else {
            continue;
        };
        let Ok(depth) = translate_mesh_expansion_depth_only(c) else {
            continue;
        };
        if depth.bytes_per_group >= full.bytes_per_group {
            continue;
        }
        for variant in [full, depth] {
            fs::write(&file, variant.compute.dxil).unwrap();
            let out = Command::new(&dxc)
                .arg("-dumpbin")
                .arg(&file)
                .output()
                .unwrap();
            fs::remove_file(&file).unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            for line in String::from_utf8(out.stdout).unwrap().lines() {
                if [" fmul ", " fadd ", " fsub ", " fdiv "]
                    .iter()
                    .any(|op| line.contains(op))
                {
                    arithmetic += 1;
                    fast += usize::from(line.contains(" fast "));
                }
            }
        }
        pairs += 1;
    }
    eprintln!("pairs={pairs} arithmetic={arithmetic} fast={fast}");
    assert_eq!(pairs, 12);
    assert!(arithmetic > 0);
    assert_eq!(fast, 0);
}
