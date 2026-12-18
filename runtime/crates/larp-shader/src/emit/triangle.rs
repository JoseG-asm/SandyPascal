//! Triangle inputs for a rasterizer without native barycentrics. A geometry
//! stage supplies ordinary interpolants for the weights, and flat copies of
//! only the corner values a pixel shader reads.

use super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::container::SigElement;
use super::shader::{Geometry, Shader};
use crate::ShaderError;
use crate::dxbc::{Container, FourCC};

const WEIGHTS: &str = "VICTORYWEIGHTS";
const CORNER: &str = "VICTORYCORNER";
const REGISTERS: u32 = 32;

thread_local! {
    static ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Emit a pixel shader with additional ordinary triangle inputs instead of
/// using the rasterizer's optional barycentric operations.
pub fn with_triangle_inputs<R>(emit: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            ENABLED.set(self.0);
        }
    }
    let _restore = Restore(ENABLED.replace(true));
    emit()
}

pub(super) fn enabled() -> bool {
    ENABLED.get()
}

/// Whether the translator's DXIL declares the optional Barycentrics feature.
pub fn needs_barycentrics(dxil: &[u8]) -> bool {
    Container::parse(dxil).ok().is_some_and(|c| {
        c.part(FourCC::SFI0)
            .and_then(|p| p.data.first_chunk::<8>())
            .is_some_and(|bits| u64::from_le_bytes(*bits) & 0x2_0000 != 0)
    })
}

fn extra_input(
    inputs: &mut Vec<SigElement>,
    name: &str,
    index: u32,
    interp: u8,
    comp: u8,
    cols: u8,
) -> Result<usize, &'static str> {
    if let Some(id) = inputs
        .iter()
        .position(|e| e.name == name && e.index == index)
    {
        return Ok(id);
    }
    let (row, col) = (0..REGISTERS)
        .find_map(|row| {
            let mut used = 0u8;
            for e in inputs.iter().filter(|e| e.row == Some(row)) {
                if e.kind != 0 || e.interp != interp {
                    return None;
                }
                used |= ((1 << e.cols) - 1) << e.col;
            }
            (0..=4 - cols)
                .find(|&col| used & (((1 << cols) - 1) << col) == 0)
                .map(|col| (row, col))
        })
        .ok_or("triangle inputs exceed the pixel shader's signature")?;
    let id = inputs.len();
    inputs.push(SigElement {
        name: name.into(),
        index,
        kind: 0,
        comp,
        interp,
        row: Some(row),
        col,
        cols,
        usage: 0,
        half: false,
    });
    Ok(id)
}

pub(super) fn weights(inputs: &mut Vec<SigElement>, mode: u8) -> Result<usize, &'static str> {
    extra_input(inputs, WEIGHTS, u32::from(mode), mode, 9, 2)
}

pub(super) fn corner(
    inputs: &mut Vec<SigElement>,
    id: usize,
    col: u8,
    vertex: u8,
) -> Result<usize, &'static str> {
    let e = &inputs[id];
    let row = e
        .row
        .ok_or("a corner value without a pixel input register")?;
    if e.kind != 0 || !matches!(e.comp, 4 | 5 | 9) {
        return Err("a corner value of a system input or unsupported type");
    }
    let channel = row * 4 + u32::from(e.col + col);
    let index = channel * 2 + u32::from(vertex - 1);
    extra_input(inputs, CORNER, index, 1, e.comp, 1)
}

fn sig(dxil: &[u8], part: FourCC) -> Result<Vec<SigElement>, ShaderError> {
    let c = Container::parse(dxil)?;
    c.part(part)
        .map_or_else(|| Ok(Vec::new()), |p| super::signature(p.data))
}

/// The geometry stage for a VS and a PS emitted with [`with_triangle_inputs`].
/// An ordinary PS needs no additional stage.
pub fn triangle_inputs_gs(vs: &[u8], ps: &[u8]) -> Result<Option<Vec<u8>>, ShaderError> {
    let ps = sig(ps, FourCC::ISG1)?;
    if !ps.iter().any(|e| e.name == WEIGHTS || e.name == CORNER) {
        return Ok(None);
    }
    let mut inputs = sig(vs, FourCC::OSG1)?;
    if let Some(psv) = Container::parse(vs)?.part(FourCC::PSV0) {
        vertex_output_interpolation(psv.data, &mut inputs)?;
    }
    build(inputs, &ps).map(Some)
}

#[cfg(all(windows, any(test, feature = "host")))]
#[allow(dead_code)]
pub(super) fn generated(e: &SigElement) -> bool {
    e.name == WEIGHTS || e.name == CORNER
}

fn load_in(s: &mut Shader, block: usize, id: usize, col: u8, vertex: u32) -> V {
    let (name, ty) = if s.inputs[id].comp == 9 {
        ("loadInput.f32", s.t.f32)
    } else {
        ("loadInput.i32", s.t.i32)
    };
    let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), s.m.i32(vertex)];
    s.op(block, name, Attr::ReadNone, ty, 4, &args)
}

fn vertex_output_interpolation(
    mut data: &[u8],
    outputs: &mut [SigElement],
) -> Result<(), ShaderError> {
    const TRUNCATED: ShaderError =
        ShaderError::Malformed("truncated vertex pipeline validation data");
    fn take<'a>(data: &mut &'a [u8], len: usize) -> Result<&'a [u8], ShaderError> {
        let (head, tail) = data.split_at_checked(len).ok_or(TRUNCATED)?;
        *data = tail;
        Ok(head)
    }
    fn size(data: &mut &[u8]) -> Result<usize, ShaderError> {
        Ok(u32::from_le_bytes(take(data, 4)?.try_into().unwrap()) as usize)
    }
    let info_size = size(&mut data)?;
    let info = take(&mut data, info_size)?;
    if info.len() < 36 || info[24] != 1 || info[29] == 0 {
        return Ok(());
    }
    let resources = size(&mut data)?;
    if resources != 0 {
        let stride = size(&mut data)?;
        take(&mut data, resources.checked_mul(stride).ok_or(TRUNCATED)?)?;
    }
    let strings = size(&mut data)?;
    take(&mut data, strings)?;
    let indices = size(&mut data)?;
    take(&mut data, indices.checked_mul(4).ok_or(TRUNCATED)?)?;
    let stride = size(&mut data)?;
    if stride < 16 {
        return Err(TRUNCATED);
    }
    let count = usize::from(info[28]) + usize::from(info[29]);
    let elements = take(&mut data, count.checked_mul(stride).ok_or(TRUNCATED)?)?;
    for record in elements.chunks_exact(stride).skip(usize::from(info[28])) {
        let packed = record[10];
        if packed & 0x40 == 0 {
            continue;
        }
        if record[13] > 7 {
            return Err(ShaderError::Malformed(
                "invalid vertex output interpolation",
            ));
        }
        let first = u32::from(record[9]);
        let rows = first..first + u32::from(record[8]);
        for output in outputs.iter_mut().filter(|e| {
            e.row.is_some_and(|r| rows.contains(&r))
                && e.col == ((packed >> 4) & 3)
                && e.cols == (packed & 15)
                && e.kind == record[11]
        }) {
            output.interp = record[13];
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Source {
    Vertex(usize),
    Weights,
    Corner { input: usize, col: u8, vertex: u32 },
    Primitive,
}

fn build(mut inputs: Vec<SigElement>, ps: &[SigElement]) -> Result<Vec<u8>, ShaderError> {
    let unsupported = |what| ShaderError::Unsupported { offset: 0, what };
    if inputs.iter().any(|e| e.row.is_none())
        || !inputs
            .iter()
            .any(|e| e.kind == 3 && e.comp == 9 && e.cols == 4)
    {
        return Err(unsupported(
            "triangle inputs without a packed vertex signature and position",
        ));
    }
    for e in &mut inputs {
        e.usage = (1 << e.cols) - 1;
    }
    let mut outputs = Vec::with_capacity(inputs.len() + ps.len());
    let mut sources = Vec::with_capacity(inputs.len() + ps.len());
    for (id, e) in inputs.iter().enumerate() {
        if e.kind != 0 {
            outputs.push(e.clone());
            sources.push(Source::Vertex(id));
        } else if let Some(p) = ps.iter().find(|p| {
            p.kind == 0
                && p.name != WEIGHTS
                && p.name != CORNER
                && p.name.eq_ignore_ascii_case(&e.name)
                && p.index == e.index
        }) {
            let mut out = e.clone();
            out.cols = out.cols.min(p.cols);
            out.usage = (1 << out.cols) - 1;
            if let Some(shared_interp) = ps.iter().find_map(|g| {
                (g.row == out.row).then_some(match g.name.as_str() {
                    WEIGHTS => Some(g.index as u8),
                    CORNER => Some(1),
                    _ => None,
                })?
            }) {
                out.interp = shared_interp;
            }
            outputs.push(out);
            sources.push(Source::Vertex(id));
        }
    }
    for e in ps {
        let (source, interp) = match e.name.as_str() {
            WEIGHTS if (2..=7).contains(&e.index) && e.comp == 9 && e.cols == 2 => {
                (Source::Weights, e.index as u8)
            }
            CORNER if e.cols == 1 => {
                let (row, col) = (e.index / 8, (e.index / 2 % 4) as u8);
                let base = ps
                    .iter()
                    .find(|p| {
                        p.kind == 0
                            && p.name != WEIGHTS
                            && p.name != CORNER
                            && p.row == Some(row)
                            && (p.col..p.col + p.cols).contains(&col)
                    })
                    .ok_or_else(|| unsupported("a triangle corner with no source pixel input"))?;
                let col = col - base.col;
                let input = inputs
                    .iter()
                    .position(|v| {
                        v.name.eq_ignore_ascii_case(&base.name)
                            && v.index == base.index
                            && v.kind == 0
                            && v.comp == e.comp
                            && col < v.cols
                    })
                    .ok_or_else(|| {
                        unsupported("a triangle corner with no matching vertex output")
                    })?;
                (
                    Source::Corner {
                        input,
                        col,
                        vertex: e.index % 2 + 1,
                    },
                    1,
                )
            }
            WEIGHTS | CORNER => return Err(unsupported("an invalid triangle input")),
            _ if e.kind == 10 => (Source::Primitive, 1),
            _ => continue,
        };
        if e.row.is_none()
            || outputs.iter().any(|o| {
                o.row == e.row
                    && (o.interp != interp || (o.col < e.col + e.cols && e.col < o.col + o.cols))
            })
        {
            return Err(unsupported(
                "a triangle input overlaps a geometry output register",
            ));
        }
        outputs.push(SigElement {
            interp,
            usage: (1 << e.cols) - 1,
            ..e.clone()
        });
        sources.push(source);
    }
    let mut s = Shader::new(false);
    s.geometry = Some(Geometry { max_vertices: 3 });
    s.inputs = inputs;
    s.outputs = outputs;
    let b = s.entry;
    // Skip emitting completely degenerate triangles (e.g. culled meshlets
    // collapsed to (0,0,0,1) in `mesh_expand`) so Pascal's geometry stream-out
    // and clipper do zero work for culled primitives.
    let pos_input = s
        .inputs
        .iter()
        .position(|e| e.kind == 3 && e.comp == 9 && e.cols == 4)
        .expect("position input verified above");
    let mut all_equal: Option<V> = None;
    for col in 0..4u8 {
        let v0 = load_in(&mut s, b, pos_input, col, 0);
        let v1 = load_in(&mut s, b, pos_input, col, 1);
        let v2 = load_in(&mut s, b, pos_input, col, 2);
        let p0 = s.m.cast(b, Cast::Bitcast, v0, s.t.i32);
        let p1 = s.m.cast(b, Cast::Bitcast, v1, s.t.i32);
        let p2 = s.m.cast(b, Cast::Bitcast, v2, s.t.i32);
        let eq01 = s.m.cmp(b, pred::EQ, p0, p1);
        let eq02 = s.m.cmp(b, pred::EQ, p0, p2);
        let eq = s.m.bin(b, Bin::And, eq01, eq02);
        all_equal = Some(match all_equal {
            None => eq,
            Some(prev) => s.m.bin(b, Bin::And, prev, eq),
        });
    }
    let emit_bb = s.m.new_block();
    let done_bb = s.m.new_block();
    s.m.terminate(
        b,
        Term::CondBr(all_equal.expect("four position columns"), done_bb, emit_bb),
    );

    let mut corners: Vec<Option<V>> = vec![None; sources.len()];
    for (id, source) in sources.iter().enumerate() {
        corners[id] = match *source {
            Source::Corner { input, col, vertex } => {
                Some(load_in(&mut s, emit_bb, input, col, vertex))
            }
            Source::Primitive => Some(s.op(
                emit_bb,
                "primitiveID.i32",
                Attr::ReadNone,
                s.t.i32,
                108,
                &[],
            )),
            _ => None,
        };
    }
    let stream = s.m.i8(0);
    for vertex in 0..3 {
        for (id, source) in sources.iter().enumerate() {
            let op = if s.outputs[id].comp == 9 {
                "storeOutput.f32"
            } else {
                "storeOutput.i32"
            };
            for col in 0..s.outputs[id].cols {
                let value = match *source {
                    Source::Vertex(input) => load_in(&mut s, emit_bb, input, col, vertex),
                    Source::Weights => s.m.f32(if vertex == u32::from(col) + 1 {
                        1.0f32.to_bits()
                    } else {
                        0
                    }),
                    _ => corners[id].unwrap(),
                };
                let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), value];
                s.op(emit_bb, op, Attr::NoUnwind, s.t.void, 5, &args);
            }
        }
        s.op(
            emit_bb,
            "emitStream",
            Attr::NoUnwind,
            s.t.void,
            97,
            &[stream],
        );
    }
    s.m.terminate(emit_bb, Term::Br(done_bb));
    s.m.terminate(done_bb, Term::Ret);
    Ok(s.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_input_packs_into_matching_interp_free_columns() {
        let mut inputs = vec![
            SigElement {
                name: "SV_Position".into(),
                index: 0,
                kind: 3,
                comp: 9,
                interp: 4,
                row: Some(0),
                col: 0,
                cols: 4,
                usage: 15,
                half: false,
            },
            SigElement {
                name: "TEXCOORD".into(),
                index: 0,
                kind: 0,
                comp: 9,
                interp: 1,
                row: Some(1),
                col: 0,
                cols: 3,
                usage: 7,
                half: false,
            },
            SigElement {
                name: "TEXCOORD".into(),
                index: 1,
                kind: 0,
                comp: 9,
                interp: 2,
                row: Some(2),
                col: 0,
                cols: 2,
                usage: 3,
                half: false,
            },
        ];
        let c_id = corner(&mut inputs, 1, 0, 1).unwrap();
        assert_eq!(
            (inputs[c_id].row, inputs[c_id].col, inputs[c_id].cols),
            (Some(1), 3, 1)
        );
        let w_id = weights(&mut inputs, 2).unwrap();
        assert_eq!(
            (inputs[w_id].row, inputs[w_id].col, inputs[w_id].cols),
            (Some(2), 2, 2)
        );
    }
}
