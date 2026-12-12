// The GPU renderer's shader, WGSL compiled to SPIR-V here (with naga), so the
// binary carries no shader compiler.
fn main() {
    println!("cargo:rerun-if-changed=src/gfx/shader.wgsl");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "gpu")]
    {
        use naga::back::spv;
        use naga::proc::{BoundsCheckPolicies, BoundsCheckPolicy};
        let src = std::fs::read_to_string("src/gfx/shader.wgsl").expect("shader.wgsl");
        let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
        let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{e:?}"));
        let mut opts = spv::Options::default();
        // Vulkan's clip space is y-down: flip in the vertex shader. No debug info.
        opts.flags = spv::WriterFlags::ADJUST_COORDINATE_SPACE;
        // As wgpu compiled it (the renderer used wgpu before).
        opts.bounds_check_policies = BoundsCheckPolicies {
            index: BoundsCheckPolicy::Restrict,
            buffer: BoundsCheckPolicy::Unchecked,
            image_load: BoundsCheckPolicy::Restrict,
            binding_array: BoundsCheckPolicy::Unchecked,
        };
        let words = spv::write_vec(&module, &info, &opts, None).unwrap_or_else(|e| panic!("{e:?}"));
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("shader.spv");
        std::fs::write(out, bytes).expect("write shader.spv");
    }
}
