//! The shaders must be valid on WebGPU and translate to WebGL2 (GLSL ES 3.00).

use naga::back::glsl;
use naga::valid::{Capabilities, ValidationFlags, Validator};

#[test]
fn shaders_are_valid_and_translate_to_webgl2() {
    let [trace, resolve] = ferrous_pathtracer::shader_sources();
    for (code, entries) in [(trace, vec!["fs_trace"]), (resolve, vec!["fs_split", "fs_clean", "fs_grade"])] {
        let module = naga::front::wgsl::parse_str(&code).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&code)));
        let info = Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&module).unwrap_or_else(|e| panic!("{e:?}"));
        for entry in entries {
            let options = glsl::Options { version: glsl::Version::Embedded { version: 300, is_webgl: true }, ..Default::default() };
            let pipeline = glsl::PipelineOptions { shader_stage: naga::ShaderStage::Fragment, entry_point: entry.into(), multiview: None };
            let mut out = String::new();
            glsl::Writer::new(&mut out, &module, &info, &options, &pipeline, Default::default())
                .and_then(|mut w| w.write())
                .unwrap_or_else(|e| panic!("{entry}: {e}"));
            assert!(out.contains("void main()"));
        }
    }
}

/// Chrome rejects `a * b ^ c` although naga accepts it.
#[test]
fn binary_xor_never_mixes_with_other_operators() {
    for code in ferrous_pathtracer::shader_sources() {
        for line in code.lines().filter(|l| l.contains(" ^ ")) {
            // Drop what is inside parentheses, from the innermost out.
            let mut flat = line.to_string();
            while let Some(end) = flat.find(')') {
                let start = flat[..end].rfind('(').unwrap_or(end);
                flat.replace_range(start..=end, "_");
            }
            assert!(!(flat.contains(" ^ ") && [" * ", " + ", " - ", " >> ", " << "].iter().any(|op| flat.contains(op))), "{line}");
        }
    }
}
