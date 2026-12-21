//! A compute meshlet and a vertex shader which pulls its triangle corners.
//! The device buffer contains one fixed-size record per dispatched group.

use super::HostShader;
use super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::container::SigElement;
use super::shader::Shader;
use crate::ShaderError;
use crate::native::{HwStage, StageIo};

/// The compute UAV and the raster vertex SRV in the translator's root space.
pub const SLOT_MESH_DATA: u8 = 251;
pub(super) const CULLED: u32 = 1 << 31;
const CLIP_VECTOR_0: u32 = 1 << 22;

pub struct MeshExpansion {
    pub compute: HostShader,
    pub vertex: HostShader,
    pub bytes_per_group: u32,
    pub vertices_per_group: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub bytes_per_group: u32,
    pub vertices: u32,
    pub primitives: u32,
    pub clip_columns: u8,
    /// 16-byte-aligned byte offset from `group_base` for each packed row.
    row_offset: [u32; 32],
    /// First present column (`0..4`) in each packed row.
    row_min_col: [u8; 32],
    /// Number of contiguous columns (`1..=4`) stored per vertex in each row (0 = absent).
    row_cols: [u8; 32],
}

impl Layout {
    pub(super) fn new(
        io: &StageIo,
        outputs: &[SigElement],
        prims: &[SigElement],
    ) -> Result<Self, ShaderError> {
        let unsupported = |what| ShaderError::Unsupported { offset: 0, what };
        let StageIo::Ms(mesh) = io else {
            return Err(unsupported("mesh expansion of a non-mesh program"));
        };
        if mesh.topology != 2
            || mesh.lds_bytes != 0
            || !prims.is_empty()
            || !(1..=128).contains(&mesh.threads)
            || !(1..=256).contains(&mesh.max_vertices)
            || !(1..=256).contains(&mesh.max_primitives)
            || outputs
                .iter()
                .any(|e| !matches!(e.kind, 0 | 3 | 6) || e.row.is_none_or(|r| r >= 32))
            || !outputs
                .iter()
                .any(|e| e.kind == 3 && e.comp == 9 && e.col == 0 && e.cols == 4)
        {
            return Err(unsupported(
                "mesh expansion requires triangle output, a position and no LDS or primitive attributes",
            ));
        }
        // PA_CL_VS_OUT_CNTL: a dense set of enabled clip planes in the
        // first distance vector, with no preceding miscellaneous export.
        // The existing pos1 mapping uses this order. Match the physical
        // mask to the DXIL signature before relying on it.
        let mut clip = outputs.iter().filter(|e| e.kind == 6);
        let clip_columns = match clip.next() {
            None if mesh.clip_cntl == 0 => 0,
            Some(e)
                if e.comp == 9
                    && !e.half
                    && e.index == 0
                    && (1..=4).contains(&e.cols)
                    && clip.next().is_none()
                    && mesh.clip_cntl == (CLIP_VECTOR_0 | ((1u32 << e.cols) - 1)) =>
            {
                e.cols
            }
            _ => {
                return Err(unsupported(
                    "a mesh clip mask outside the first packed distance vector",
                ));
            }
        };
        // Each compute lane `flat` (`0..mesh.threads`) only exports vertex
        // `flat` and primitive `flat`, so indices `>= mesh.threads` are never
        // written and can be clamped out of the scratch record and draw count.
        let vertices = mesh.max_vertices.min(mesh.threads);
        let primitives = mesh.max_primitives.min(mesh.threads);
        // Pack only used output rows and only each row's live column span
        // (`1..=4` dwords/vertex) in Structure-of-Arrays (SoA) order so every
        // 32-lane warp writes 1/2/3/4 contiguous 128B cache lines per row with
        // zero wasted padding holes and 100% lossless bit-exact precision.
        let mut min_col = [4u8; 32];
        let mut max_col = [0u8; 32];
        for e in outputs {
            if let Some(r) = e.row {
                let idx = r as usize;
                min_col[idx] = min_col[idx].min(e.col);
                max_col[idx] = max_col[idx].max(e.col + e.cols);
            }
        }
        // Align the primitive index section and every row start to 16 bytes so
        // `bytes_per_group` and 4-component rows stay 16B-aligned (STG.E.128 /
        // LDG.E.128) and 2-component rows stay 8B-aligned (STG.E.64 / LDG.E.64).
        let prim_bytes = (primitives * 4).next_multiple_of(16);
        let mut row_offset = [0u32; 32];
        let mut row_min_col = [0u8; 32];
        let mut row_cols = [0u8; 32];
        let mut cursor = prim_bytes;
        for r in 0..32 {
            if max_col[r] > min_col[r] {
                let cols = max_col[r] - min_col[r];
                debug_assert!((1..=4).contains(&cols));
                row_offset[r] = cursor;
                row_min_col[r] = min_col[r];
                row_cols[r] = cols;
                cursor += (vertices * u32::from(cols) * 4).next_multiple_of(16);
            }
        }
        Ok(Self {
            bytes_per_group: cursor,
            vertices,
            primitives,
            clip_columns,
            row_offset,
            row_min_col,
            row_cols,
        })
    }

    /// Dwords of thread-group shared memory used for primitive indices plus
    /// per-vertex position written+frustum outcode (and optional clip) words.
    pub(super) fn lds_dwords(self) -> u32 {
        self.primitives + self.vertices * (1 + u32::from(self.clip_columns != 0))
    }

    pub(super) fn lds_written_offset(self) -> u32 {
        self.primitives
    }

    pub(super) fn lds_clip_offset(self) -> u32 {
        self.primitives + self.vertices
    }

    pub(super) fn group_base(self, s: &mut Shader, group: V) -> V {
        let stride = s.m.i32(self.bytes_per_group);
        s.m.bin(s.entry, Bin::Mul, group, stride)
    }

    pub(super) fn primitive_at(self, s: &mut Shader, block: usize, base: V, primitive: V) -> V {
        offset(s, block, base, primitive, 4, 0)
    }

    #[inline]
    pub(super) fn row_stride_bytes(self, row: usize) -> u32 {
        u32::from(self.row_cols[row]) * 4
    }

    pub(super) fn row_vertex_at(
        self,
        s: &mut Shader,
        block: usize,
        base: V,
        vertex: V,
        row: usize,
    ) -> V {
        let stride = self.row_stride_bytes(row);
        debug_assert!(stride != 0);
        offset(s, block, base, vertex, stride, self.row_offset[row])
    }

    #[inline]
    pub(super) fn sub_col(self, e: &SigElement, col: u8) -> u8 {
        let row = e.row.expect("packed mesh output") as usize;
        debug_assert!(self.row_cols[row] != 0);
        (e.col + col) - self.row_min_col[row]
    }

    #[inline]
    pub(super) fn store_align(self, row: usize, first_sub_col: u8, count: usize) -> u32 {
        let stride = self.row_stride_bytes(row);
        let byte_off = u32::from(first_sub_col) * 4;
        if count == 4 && stride == 16 && byte_off == 0 {
            16
        } else if count == 2 && stride.is_multiple_of(8) && byte_off.is_multiple_of(8) {
            8
        } else {
            4
        }
    }
}

pub(super) fn lds_store(s: &mut Shader, block: usize, index: V, value: V) {
    let lds = s.lds();
    let ptr = s.m.element(block, lds, index);
    s.m.store(block, ptr, value);
}

pub(super) fn lds_load(s: &mut Shader, block: usize, index: V) -> V {
    let lds = s.lds();
    let ptr = s.m.element(block, lds, index);
    s.m.load(block, ptr)
}

fn offset(s: &mut Shader, block: usize, base: V, index: V, stride: u32, tail: u32) -> V {
    let stride = s.m.i32(stride);
    let step = s.m.bin(block, Bin::Mul, index, stride);
    let at = s.m.bin(block, Bin::Add, base, step);
    let tail = s.m.i32(tail);
    s.m.bin(block, Bin::Add, at, tail)
}

pub(super) fn write(s: &mut Shader, block: usize, at: V, value: V) {
    write_words_aligned(s, block, at, &[value], 4);
}

pub(super) fn write_words_aligned(s: &mut Shader, block: usize, at: V, values: &[V], align: u32) {
    let output = s.root_uav_handle(SLOT_MESH_DATA);
    let undef = s.m.undef(s.t.i32);
    let mut words = [undef; 4];
    words[..values.len()].copy_from_slice(values);
    let (mask, alignment) = (s.m.i8((1 << values.len()) - 1), s.m.i32(align));
    s.op(
        block,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        s.t.void,
        140,
        &[
            output, at, undef, words[0], words[1], words[2], words[3], mask, alignment,
        ],
    );
}

fn load_aligned(s: &mut Shader, block: usize, at: V, mask: u8, align: u32) -> V {
    let input = s.root_srv_handle(SLOT_MESH_DATA);
    let undef = s.m.undef(s.t.i32);
    let (mask, alignment) = (s.m.i8(mask), s.m.i32(align));
    s.op(
        block,
        "rawBufferLoad.f32",
        Attr::ReadOnly,
        s.t.res_ret,
        139,
        &[input, at, undef, mask, alignment],
    )
}

fn word(s: &mut Shader, block: usize, loaded: V, index: u32) -> V {
    let value = s.m.extract(block, loaded, index);
    s.m.cast(block, Cast::Bitcast, value, s.t.i32)
}

fn read(s: &mut Shader, block: usize, at: V) -> V {
    let loaded = load_aligned(s, block, at, 1, 4);
    word(s, block, loaded, 0)
}

/// VertexID selects the corner and InstanceID selects the meshlet. Every
/// corner makes the same validity decision, including the vertex-written
/// masks, so an invalid primitive always has zero area.
pub(super) fn vertex_shader(layout: Layout, outputs: Vec<SigElement>) -> HostShader {
    let mut s = Shader::new(false);
    s.outputs = outputs;
    for (row, (name, kind)) in [("SV_VertexID", 1), ("SV_InstanceID", 2)]
        .into_iter()
        .enumerate()
    {
        s.inputs.push(SigElement {
            name: name.into(),
            index: 0,
            kind,
            comp: 5,
            interp: 0,
            row: Some(row as u32),
            col: 0,
            cols: 1,
            usage: 1,
            half: false,
        });
    }
    let b = s.entry;
    let mut id = |slot| {
        let args = [s.m.i32(slot), s.m.i32(0), s.m.i8(0), s.m.undef(s.t.i32)];
        s.op(b, "loadInput.i32", Attr::ReadNone, s.t.i32, 4, &args)
    };
    let (vertex, group) = (id(0), id(1));
    let base = layout.group_base(&mut s, group);
    let three = s.m.i32(3);
    let primitive = s.m.bin(b, Bin::UDiv, vertex, three);
    let corner = s.m.bin(b, Bin::URem, vertex, three);
    let primitive_at = layout.primitive_at(&mut s, b, base, primitive);
    let packed = read(&mut s, b, primitive_at);
    let zero = s.m.i32(0);
    let one_f = s.m.i32(1f32.to_bits());
    let neg_two_f = s.m.i32((-2.0f32).to_bits());
    let mask = s.m.i32(0x1ff);
    let prim_ok = s.m.cmp(b, pred::SGE, packed, zero);

    let emit_valid = s.m.new_block();
    let emit_degenerate = s.m.new_block();
    let done = s.m.new_block();
    s.m.terminate(b, Term::CondBr(prim_ok, emit_valid, emit_degenerate));

    // The compute epilogue already validated bounds, vertex-written flags,
    // degenerate indices, clip planes, and 5-plane homogeneous frustum outcodes
    // in on-chip LDS and wrote `CULLED` for any rejected primitive, so the
    // vertex shader only unpacks this corner's index and pulls surviving data.
    let ten = s.m.i32(10);
    let shift = s.m.bin(emit_valid, Bin::Mul, corner, ten);
    let shifted = s.m.bin(emit_valid, Bin::LShr, packed, shift);
    let index = s.m.bin(emit_valid, Bin::And, shifted, mask);
    let mut row_at: [Option<V>; 32] = [None; 32];

    for id in 0..s.outputs.len() {
        let e = &mut s.outputs[id];
        e.usage = (1 << e.cols) - 1;
        let cols = e.cols;
        let float = e.comp == 9;
        let position = e.kind == 3;
        let row = s.outputs[id].row.expect("packed mesh output") as usize;
        let first_sub_col = layout.sub_col(&s.outputs[id], 0);
        let v_at = match row_at[row] {
            Some(v) => v,
            None => {
                let v = layout.row_vertex_at(&mut s, emit_valid, base, index, row);
                row_at[row] = Some(v);
                v
            }
        };
        let byte_off = u32::from(first_sub_col) * 4;
        // A signature element's components occupy consecutive dwords within its packed row.
        let address = if byte_off == 0 {
            v_at
        } else {
            let offset = s.m.i32(byte_off);
            s.m.bin(emit_valid, Bin::Add, v_at, offset)
        };
        let align = layout.store_align(row, first_sub_col, usize::from(cols));
        let loaded = load_aligned(&mut s, emit_valid, address, (1 << cols) - 1, align);
        for col in 0..cols {
            let val = word(&mut s, emit_valid, loaded, col.into());
            let (name, val) = if float {
                (
                    "storeOutput.f32",
                    s.m.cast(emit_valid, Cast::Bitcast, val, s.t.f32),
                )
            } else {
                ("storeOutput.i32", val)
            };
            let args = [s.m.i32(id as u32), zero, s.m.i8(col), val];
            s.op(emit_valid, name, Attr::NoUnwind, s.t.void, 5, &args);
        }
        // Culled primitive: write finite off-screen degenerate position (-2, -2, -2, 1)
        // so both zero-area and frustum-clip checks reject it before rasterization.
        for col in 0..cols {
            let val = if position {
                if col == 3 { one_f } else { neg_two_f }
            } else {
                zero
            };
            let (name, val) = if float {
                (
                    "storeOutput.f32",
                    s.m.cast(emit_degenerate, Cast::Bitcast, val, s.t.f32),
                )
            } else {
                ("storeOutput.i32", val)
            };
            let args = [s.m.i32(id as u32), zero, s.m.i8(col), val];
            s.op(emit_degenerate, name, Attr::NoUnwind, s.t.void, 5, &args);
        }
    }
    s.m.terminate(emit_valid, Term::Br(done));
    s.m.terminate(emit_degenerate, Term::Br(done));
    s.m.terminate(done, Term::Ret);
    HostShader {
        stage: HwStage::Vs,
        dxil: s.finish(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: vec![SLOT_MESH_DATA],
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
    }
}
