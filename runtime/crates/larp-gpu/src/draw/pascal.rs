use super::*;
use crate::hostmem::Pool;
use crate::pipeline::host::MeshDraw;

const SCRATCH_BYTES: u64 = 96 << 20;

fn scratch(list: &HostList, bytes: u64) -> Option<ID3D12Resource> {
    static BANKS: [std::sync::OnceLock<ID3D12Resource>; 2] =
        [const { std::sync::OnceLock::new() }; 2];
    if list.compute || bytes == 0 || bytes > u64::from(u32::MAX) {
        return None;
    }
    let host = crate::host::host()?;
    let bank = &BANKS[list.title_queue];
    if bytes <= SCRATCH_BYTES {
        if let Some(buffer) = bank.get() {
            return Some(buffer.clone());
        }
        let buffer = host.uav_buffer(Pool::Bind, SCRATCH_BYTES)?;
        let _ = bank.set(buffer);
        return bank.get().cloned();
    }
    let buffer = host.uav_buffer(Pool::Bind, bytes)?;
    list.keep(&buffer);
    Some(buffer)
}

impl State {
    fn is_shadow_mesh_pass(&self) -> bool {
        static POLICY: std::sync::OnceLock<ShadowMeshPolicy> = std::sync::OnceLock::new();
        let policy = *POLICY.get_or_init(|| {
            std::env::var("LARP_SKIP_SHADOW_MESH")
                .ok()
                .map_or(ShadowMeshPolicy::KEEP_ALL, |v| parse_shadow_mesh_policy(&v))
        });
        if !policy.active() {
            return false;
        }
        if !self.target_handles.iter().all(|&t| t == 0) || self.depth_handle == 0 {
            return false;
        }
        let Some(vp) = self.viewports.first() else {
            return false;
        };
        if !(vp.Width > 0.0 && vp.Width == vp.Height) {
            return false;
        }
        let Some(record) = self.depth_view else {
            return false;
        };
        let Some(tex) = crate::resource::host_resource(record.resource) else {
            return false;
        };
        let desc = unsafe { tex.GetDesc() };
        let (tex_w, tex_h, array_size) = (desc.Width as u32, desc.Height, u32::from(desc.DepthOrArraySize));
        let tile = vp.Width.round() as u32;
        let first_slice = record
            .depth_desc()
            .filter(|d| d.ViewDimension == D3D12_DSV_DIMENSION_TEXTURE2DARRAY)
            .map_or(0, |d| unsafe { d.Anonymous.Texture2DArray.FirstArraySlice });
        let cascade_idx = if first_slice > 0 {
            first_slice
        } else if tex_w > 0
            && tex_h > 0
            && (tex_w as f32 > vp.Width + 0.5 || tex_h as f32 > vp.Height + 0.5)
        {
            let cols = ((tex_w as f32 / vp.Width).round() as u32).max(1);
            let col = (vp.TopLeftX / vp.Width).round().max(0.0) as u32;
            let row = (vp.TopLeftY / vp.Height).round().max(0.0) as u32;
            row.saturating_mul(cols).saturating_add(col)
        } else {
            0
        };
        policy.should_skip(tex_w, tex_h, array_size, tile, cascade_idx)
    }

    fn mesh_compute(&mut self, list: &HostList, mesh: &MeshDraw, gpu: u64) -> bool {
        if !self.bind_from(list, &mesh.expansion, true, false) {
            return false;
        }
        // SAFETY: on the open list, the expansion root has a raw UAV at this slot.
        unsafe { list.list.SetComputeRootUnorderedAccessView(mesh.uav, gpu) };
        true
    }

    fn mesh_raster(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
        mesh: &MeshDraw,
        gpu: u64,
    ) -> bool {
        if !self.prepare_selected(list, p, false) {
            return false;
        }
        // SAFETY: the raster root has a raw SRV at this slot and the VS emits triangle lists.
        unsafe {
            list.list.SetGraphicsRootShaderResourceView(mesh.srv, gpu);
            if self.host_topology != Some(4) {
                list.list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(4));
            }
        }
        self.host_topology = Some(4);
        true
    }

    pub(super) fn dispatch_pascal_mesh(&mut self, list: &HostList, groups: u32) -> bool {
        if list.compute {
            return false;
        }
        if self.is_shadow_mesh_pass() || groups == 0 {
            return true;
        }
        if crate::pipeline::is_skipped(self.pipeline as This) {
            return false;
        }
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        let p = self.quad_pipeline(p);
        let Some(mesh) = &p.mesh_draw else {
            return false;
        };
        list.note_gpu_work();
        list.bump_indirect_epoch();
        let ran = self.draw_expanded(list, p, mesh, ExpandedWork::Direct(groups));
        if ran {
            inc_drawn();
        }
        ran
    }

    pub(super) fn execute_pascal_mesh(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
        (stride, max): (u32, u32),
        arguments: u64,
        count: Option<u64>,
    ) -> bool {
        if list.compute {
            return false;
        }
        if self.is_shadow_mesh_pass() || max == 0 {
            return true;
        }
        if stride < 12 || !stride.is_multiple_of(4) {
            return false;
        }
        let Some(mesh) = &p.mesh_draw else {
            return false;
        };
        if max == 1 && count.is_none() && stride == 12 && mesh_batch_on() {
            let m = mesh;
            list.note_gpu_work();
            list.bump_indirect_epoch();
            let Some(args) = self.memo.find(arguments, 12, Asker::Indirect) else {
                return false;
            };
            args.refresh(list, arguments, 12, Ask::sized(Who::Indirect, 12));
            let Some(commands) = mesh_indirect() else {
                return false;
            };
            let Some(vertices) = u16::try_from(m.group_vertices).ok().filter(|&n| n > 0) else {
                return false;
            };
            if let Some(dispatch_sig) = &m.indirect_dispatch
                && let Some(draw_sig) = &m.indirect_draw
                && let Some(group_blocks) = u16::try_from(u64::from(m.group_bytes).div_ceil(256))
                    .ok()
                    .filter(|&b| b > 0)
            {
                let est = (u64::from(m.group_bytes) * 32)
                    .max(64 << 10)
                    .min(commands.bytes);
                if self
                    .mesh_batch
                    .as_ref()
                    .is_some_and(|b| !b.packed || b.cursor + est > b.capacity)
                {
                    self.flush_mesh_batch(list);
                }
                let Some((packed_args, at, scratch)) = self.batched_mesh_packed(
                    list,
                    &args,
                    arguments,
                    commands,
                    vertices,
                    group_blocks,
                ) else {
                    return false;
                };
                if !self.draw_expanded(
                    list,
                    p,
                    m,
                    ExpandedWork::PackedIndirect {
                        args: &packed_args,
                        at,
                        scratch: &scratch,
                        dispatch_sig,
                        draw_sig,
                        est,
                    },
                ) {
                    return false;
                }
                inc_drawn();
                return true;
            }
            let slice_bytes = mesh_indirect_slice_bytes(m.group_bytes, commands.bytes);
            let groups = (slice_bytes / u64::from(m.group_bytes)).min(u64::from(u16::MAX)) as u16;
            if groups == 0 {
                return false;
            }
            let Some((pair_args, at)) =
                self.batched_mesh_pair(list, &args, arguments, vertices, groups)
            else {
                return false;
            };
            if !self.draw_expanded(
                list,
                p,
                m,
                ExpandedWork::Indirect {
                    args: &pair_args,
                    at,
                    commands,
                    slice_bytes,
                },
            ) {
                return false;
            }
            inc_drawn();
            return true;
        }
        self.flush_mesh_batch_and_pack(list);
        let len = u64::from(stride) * u64::from(max - 1) + 12;
        let Some(args) = self.memo.find(arguments, len, Asker::Indirect) else {
            return false;
        };
        let counter = match count {
            Some(at) => {
                let Some(shadow) = self.memo.find(at, 4, Asker::Indirect) else {
                    return false;
                };
                Some((shadow, at))
            }
            None => None,
        };
        let Some(group_limit) = SCRATCH_BYTES.checked_div(u64::from(mesh.group_bytes)) else {
            return false;
        };
        let group_limit = group_limit.min(65_535) as u32;
        let Some(buffer) = scratch(list, u64::from(group_limit) * u64::from(mesh.group_bytes))
        else {
            return false;
        };
        let Some(dispatch) = host_signature_cloned(2, 12) else {
            return false;
        };
        let Some(draw) = host_signature_cloned(0, 16) else {
            return false;
        };
        args.refresh(list, arguments, len, Ask::sized(Who::Indirect, len));
        if let Some((s, at)) = &counter {
            s.refresh(list, *at, 4, Ask::sized(Who::Indirect, 4));
        }
        let Some((records, at)) = crate::indirect::mesh_records(
            list,
            (&args.buffer, args.offset(arguments)),
            counter.as_ref().map(|(s, at)| (&s.buffer, s.offset(*at))),
            stride,
            max,
            group_limit,
            mesh.group_vertices,
        ) else {
            return false;
        };
        // The argument builder bound its own PSO and compute root signature.
        self.host_pipeline = 0;
        self.host_roots[1] = 0;
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        list.note_program(|| self.program_text("indirect mesh"));
        list.bump_indirect_epoch();
        for i in 0..max {
            let arg = at + u64::from(i) * crate::indirect::MESH_ARGS_STRIDE;
            if !self.mesh_compute(list, mesh, gpu) {
                return false;
            }
            // SAFETY: the builder wrote the dispatch/draw records in INDIRECT_ARGUMENT state.
            unsafe {
                list.list
                    .ExecuteIndirect(&dispatch, 1, &records, arg, None, 0)
            };
            crate::barriers::mesh_scratch_barrier(list, &buffer, true);
            let ran = self.mesh_raster(list, p, mesh, gpu);
            if ran {
                unsafe {
                    list.list.ExecuteIndirect(
                        &draw,
                        1,
                        &records,
                        arg + crate::indirect::MESH_DRAW_OFFSET,
                        None,
                        0,
                    );
                }
            }
            crate::barriers::mesh_scratch_barrier(list, &buffer, false);
            if self.topology_set {
                self.apply_topology(list);
            }
            if !ran {
                return false;
            }
        }
        inc_drawn();
        true
    }
}

impl State {
    pub(crate) fn flush_mesh_batch(&mut self, list: &HostList) {
        let Some(mut batch) = self.mesh_batch.take() else {
            return;
        };
        batch.flush_packed_dispatch(&list.list);
        crate::barriers::mesh_scratch_barrier(list, &batch.scratch, true);
        if batch.pending.is_empty() {
            return;
        }
        let commands = mesh_indirect();
        let saved_pipeline = self.pipeline;
        let saved_graphics = std::mem::replace(&mut self.graphics, batch.replay);
        let saved_heaps = self.heaps;
        let saved_stencil = self.stencil;
        let saved_topology = self.topology;
        let saved_topology_set = self.topology_set;
        let saved_quad_mask = self.quad_mask;
        let saved_quad_classed = self.quad_classed;
        let saved_table_count = self.table_slots[0].len();
        let mut saved_tables_inline = [(0u64, Described::None); 16];
        let mut saved_tables_overflow = Vec::new();
        if saved_table_count <= saved_tables_inline.len() {
            for (dst, st) in saved_tables_inline
                .iter_mut()
                .zip(self.table_slots[0].iter())
            {
                *dst = (st.table, st.described);
            }
        } else {
            saved_tables_overflow.extend(
                self.table_slots[0]
                    .iter()
                    .map(|st| (st.table, st.described)),
            );
        }
        let l = &list.list;
        let mut last_roots: Option<(u32, u16)> = None;
        let mut last_tables: Option<(u32, u16)> = None;
        for item in batch.pending.drain(..) {
            self.pipeline = item.pipeline;
            self.quad_mask = item.quad_mask;
            self.quad_classed = None;
            let rs_key = (item.roots_start, item.roots_len);
            if last_roots != Some(rs_key) {
                last_roots = Some(rs_key);
                let rs = item.roots_start as usize;
                let re = rs + item.roots_len as usize;
                self.graphics.clear();
                self.graphics.extend_from_slice(&batch.roots[rs..re]);
            }
            let ts_key = (item.tables_start, item.tables_len);
            if last_tables != Some(ts_key) {
                last_tables = Some(ts_key);
                let ts = item.tables_start as usize;
                let te = ts + item.tables_len as usize;
                let needed_tables = &batch.table_meta[ts..te];
                if self.table_slots[0].len() < needed_tables.len() {
                    self.table_slots[0].resize_with(needed_tables.len(), SlotTable::default);
                }
                for (slot, &(tbl, desc)) in needed_tables.iter().enumerate() {
                    let st = &mut self.table_slots[0][slot];
                    if st.table != tbl || st.described != desc {
                        st.table = tbl;
                        st.described = desc;
                        st.built.made = false;
                        st.built.prior = false;
                    }
                }
            }
            self.heaps = item.heaps;
            self.stencil = item.stencil;
            self.topology = item.topology;
            self.topology_set = item.topology_set;
            let Some(p_base) = crate::pipeline::host_pipeline(self.pipeline as This) else {
                continue;
            };
            if p_base.compute || !p_base.mesh {
                continue;
            }
            let p = self.quad_pipeline(p_base);
            let Some(m) = &p.mesh_draw else {
                continue;
            };
            if self.bind(list, p, false) {
                self.targets_used(list);
                if let Some(reference) = item.stencil {
                    crate::draw::stencil_ref(list, reference);
                }
                let set_tri = self.host_topology != Some(4);
                // SAFETY: `batch.scratch` passed the UAV->VS Enhanced Buffer Barrier,
                // and `p.root` (matching `m.srv` and `m.indirect_draw`) was just bound above.
                unsafe {
                    if set_tri {
                        l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(4));
                    }
                    match &item.work {
                        PendingRasterWork::Direct(groups) => {
                            l.SetGraphicsRootShaderResourceView(m.srv, item.scratch_gpu);
                            l.DrawInstanced(m.group_vertices, *groups, 0, 0);
                        }
                        PendingRasterWork::Indirect { args, at } => {
                            l.SetGraphicsRootShaderResourceView(m.srv, item.scratch_gpu);
                            if let Some(commands) = commands {
                                l.ExecuteIndirect(
                                    &commands.draw,
                                    1,
                                    args,
                                    at + crate::mesh_batch::MESH_DRAW_OFFSET,
                                    None::<&ID3D12Resource>,
                                    0,
                                );
                            }
                        }
                        PendingRasterWork::PackedIndirect {
                            args, at, count, ..
                        } => {
                            if let Some(draw_sig) = &m.indirect_draw {
                                l.ExecuteIndirect(
                                    draw_sig,
                                    *count,
                                    args,
                                    at + crate::mesh_batch::MESH_PACKED_DRAW_OFFSET,
                                    None::<&ID3D12Resource>,
                                    0,
                                );
                            }
                        }
                    }
                }
                self.host_topology = Some(4);
            }
        }
        self.pipeline = saved_pipeline;
        self.mark_scratch_read_by_vs(&batch.scratch);
        BatchBuffers {
            roots: batch.roots,
            tables: batch.table_meta,
            pending: batch.pending,
            replay: std::mem::replace(&mut self.graphics, saved_graphics),
        }.recycle();
        self.heaps = saved_heaps;
        self.stencil = saved_stencil;
        self.topology = saved_topology;
        self.topology_set = saved_topology_set;
        self.quad_mask = saved_quad_mask;
        self.quad_classed = saved_quad_classed;
        let saved_slice = if saved_table_count <= saved_tables_inline.len() {
            &saved_tables_inline[..saved_table_count]
        } else {
            &saved_tables_overflow[..]
        };
        for (slot, &(tbl, desc)) in saved_slice.iter().enumerate() {
            let st = &mut self.table_slots[0][slot];
            if st.table != tbl || st.described != desc {
                st.table = tbl;
                st.described = desc;
                st.built.made = false;
                st.built.prior = false;
            }
        }
        if let Some(reference) = self.stencil {
            crate::draw::stencil_ref(list, reference);
        }
        if self.topology_set {
            self.apply_topology(list);
        }
    }

    /// Flushes any open expanded-mesh batch AND invalidates the indirect-argument packer pass
    /// (called before barriers, compute dispatches, copies, clears, or list cuts/close).
    pub(crate) fn flush_mesh_batch_and_pack(&mut self, list: &HostList) {
        self.flush_mesh_batch(list);
        self.mesh_pack = None;
    }

    fn open_mesh_pack(
        &mut self,
        list: &HostList,
        args: &crate::shadow::Shadow,
    ) -> Option<&mut crate::mesh_batch::Table> {
        self.flush_mesh_batch(list);
        let id = args.id();
        if let Some(pos) = self.mesh_sources.iter().position(|&(sid, _)| sid == id) {
            if pos + 1 != self.mesh_sources.len() {
                let item = self.mesh_sources.remove(pos);
                self.mesh_sources.push(item);
            }
        } else {
            if self.mesh_sources.len() >= crate::mesh_batch::SOURCES {
                self.mesh_sources.remove(0);
            }
            self.mesh_sources.push((id, args.buffer.clone()));
        }
        let mut srcs: [(u64, &ID3D12Resource); crate::mesh_batch::SOURCES] =
            std::array::from_fn(|_| (0u64, &args.buffer));
        let n = self.mesh_sources.len().min(crate::mesh_batch::SOURCES);
        for (dst, (sid, res)) in srcs.iter_mut().zip(self.mesh_sources.iter().take(n)) {
            *dst = (*sid, res);
        }
        let tbl = crate::mesh_batch::Table::open(list, &srcs[..n])?;
        self.host_pipeline = 0;
        self.host_roots[1] = 0;
        self.sent.begin(true);
        self.mesh_pack = Some(tbl);
        self.mesh_pack.as_mut()
    }

    fn batched_mesh_packed(
        &mut self,
        list: &HostList,
        args: &crate::shadow::Shadow,
        arguments: u64,
        commands: &'static MeshIndirect,
        vertices: u16,
        group_blocks: u16,
    ) -> Option<(ID3D12Resource, u64, ID3D12Resource)> {
        let id = args.id();
        let off = args.offset(arguments);
        let wave_reset = self.mesh_batch.as_ref().is_none_or(|b| !b.packed);
        let job = crate::mesh_batch::JobKind::Packed {
            vertices,
            group_blocks,
            wave_reset,
        };
        if let Some(tbl) = self.mesh_pack.as_mut()
            && let Some(at) = tbl.place(list, id, off, job)
        {
            let scratch = tbl.mesh_scratch.clone().unwrap_or_else(|| {
                let s = next_indirect_scratch(&mut self.mesh_pingpong, commands).clone();
                tbl.set_mesh_scratch(&s, commands.bytes);
                s
            });
            return Some((tbl.dst.clone(), at, scratch));
        }
        let scratch = next_indirect_scratch(&mut self.mesh_pingpong, commands).clone();
        let tbl = self.open_mesh_pack(list, args)?;
        tbl.set_mesh_scratch(&scratch, commands.bytes);
        let first_job = crate::mesh_batch::JobKind::Packed {
            vertices,
            group_blocks,
            wave_reset: true,
        };
        let at = tbl.place(list, id, off, first_job)?;
        let dst = tbl.dst.clone();
        Some((dst, at, scratch))
    }

    fn batched_mesh_pair(
        &mut self,
        list: &HostList,
        args: &crate::shadow::Shadow,
        arguments: u64,
        vertices: u16,
        groups: u16,
    ) -> Option<(ID3D12Resource, u64)> {
        let id = args.id();
        let off = args.offset(arguments);
        let job = crate::mesh_batch::JobKind::Pair { vertices, groups };
        if let Some(tbl) = self.mesh_pack.as_mut()
            && let Some(at) = tbl.place(list, id, off, job)
        {
            return Some((tbl.dst.clone(), at));
        }
        let tbl = self.open_mesh_pack(list, args)?;
        let at = tbl.place(list, id, off, job)?;
        let dst = tbl.dst.clone();
        Some((dst, at))
    }

    fn draw_expanded(
        &mut self,
        list: &HostList,
        p: &HostPipeline,
        m: &crate::pipeline::host::MeshDraw,
        work: ExpandedWork<'_>,
    ) -> bool {
        if mesh_batch_on()
            && let Some(commands) = mesh_indirect()
        {
            if let ExpandedWork::PackedIndirect {
                args,
                at,
                scratch,
                dispatch_sig,
                draw_sig,
                est,
            } = work
            {
                if self
                    .mesh_batch
                    .as_ref()
                    .is_some_and(|b| !b.packed || b.cursor + est > b.capacity)
                {
                    self.flush_mesh_batch(list);
                }
                let can_coalesce = self.mesh_batch.as_ref().is_some_and(|b| {
                    b.packed
                        && b.packed_dispatch.as_ref().is_some_and(|pd| {
                            pd.pipeline == self.pipeline
                                && pd.quad_mask == self.quad_mask
                                && pd.root_raw == m.expansion.root.as_raw() as usize
                                && self.host_roots[1] == pd.root_raw
                                && pd.heaps == self.heaps
                                && pd.args.as_raw() == args.as_raw()
                                && pd.at + u64::from(pd.count) * u64::from(crate::mesh_batch::SLOT)
                                    == at
                                && {
                                    let rs = pd.roots_start as usize;
                                    let re = rs + pd.roots_len as usize;
                                    b.roots[rs..re] == self.graphics[..]
                                }
                                && {
                                    let ts = pd.tables_start as usize;
                                    let te = ts + pd.tables_len as usize;
                                    let metas = &b.table_meta[ts..te];
                                    metas.len() == self.table_slots[0].len()
                                        && metas
                                            .iter()
                                            .zip(self.table_slots[0].iter())
                                            .all(|(&(t, d), st)| st.table == t && st.described == d)
                                }
                        })
                });
                if can_coalesce {
                    let batch = self.mesh_batch.as_mut().expect("open mesh batch");
                    batch.cursor += est;
                    let pd = batch.packed_dispatch.as_mut().expect("packed dispatch");
                    pd.count += 1;
                    let merged_raster = batch.pending.last_mut().is_some_and(|last| {
                        last.pipeline == self.pipeline
                            && last.quad_mask == self.quad_mask
                            && last.stencil == self.stencil
                            && last.topology == self.topology
                            && last.topology_set == self.topology_set
                            && matches!(
                                &mut last.work,
                                PendingRasterWork::PackedIndirect {
                                    args: la,
                                    at: lat,
                                    count: lc,
                                    ..
                                } if la.as_raw() == args.as_raw()
                                    && *lat + u64::from(*lc) * u64::from(crate::mesh_batch::SLOT) == at
                            )
                    });
                    if merged_raster {
                        if let Some(PendingMeshDraw {
                            work: PendingRasterWork::PackedIndirect { count, .. },
                            ..
                        }) = batch.pending.last_mut()
                        {
                            *count += 1;
                        }
                    } else {
                        let (rs, rl, ts, tl) =
                            (pd.roots_start, pd.roots_len, pd.tables_start, pd.tables_len);
                        batch.pending.push(PendingMeshDraw {
                            pipeline: self.pipeline,
                            quad_mask: self.quad_mask,
                            roots_start: rs,
                            roots_len: rl,
                            tables_start: ts,
                            tables_len: tl,
                            heaps: self.heaps,
                            stencil: self.stencil,
                            topology: self.topology,
                            topology_set: self.topology_set,
                            srv_slot: m.srv,
                            group_vertices: m.group_vertices,
                            scratch_gpu: 0,
                            work: PendingRasterWork::PackedIndirect {
                                args: args.clone(),
                                at,
                                count: 1,
                                draw_sig: draw_sig.clone(),
                            },
                        });
                    }
                    return true;
                }
                if let Some(batch) = self.mesh_batch.as_mut() {
                    batch.flush_packed_dispatch(&list.list);
                }
                if !self.bind_from(list, &m.expansion, true, false) {
                    return false;
                }
                if self.mesh_batch.is_none() {
                    // SAFETY: `scratch` is a live UAV buffer.
                    let scratch_gpu = unsafe { scratch.GetGPUVirtualAddress() };
                    self.ensure_scratch_writable(list, scratch, Some(commands));
                    let buffers = BatchBuffers::take();
                    self.mesh_batch = Some(MeshBatch {
                        scratch: scratch.clone(),
                        scratch_gpu,
                        capacity: commands.bytes,
                        cursor: 0,
                        packed: true,
                        packed_dispatch: None,
                        roots: buffers.roots,
                        table_meta: buffers.tables,
                        pending: buffers.pending,
                        replay: buffers.replay,
                    });
                }
                let batch = self.mesh_batch.as_mut().expect("open mesh batch");
                batch.cursor += est;
                let roots_start = batch.roots.len() as u32;
                let roots_len = self.graphics.len() as u16;
                batch.roots.extend_from_slice(&self.graphics);
                let tables_start = batch.table_meta.len() as u32;
                let tables_len = self.table_slots[0].len() as u16;
                for st in &self.table_slots[0] {
                    batch.table_meta.push((st.table, st.described));
                }
                batch.packed_dispatch = Some(PendingPackedDispatch {
                    pipeline: self.pipeline,
                    quad_mask: self.quad_mask,
                    root_raw: m.expansion.root.as_raw() as usize,
                    heaps: self.heaps,
                    roots_start,
                    roots_len,
                    tables_start,
                    tables_len,
                    args: args.clone(),
                    at,
                    count: 1,
                    dispatch_sig: dispatch_sig.clone(),
                });
                batch.pending.push(PendingMeshDraw {
                    pipeline: self.pipeline,
                    quad_mask: self.quad_mask,
                    roots_start,
                    roots_len,
                    tables_start,
                    tables_len,
                    heaps: self.heaps,
                    stencil: self.stencil,
                    topology: self.topology,
                    topology_set: self.topology_set,
                    srv_slot: m.srv,
                    group_vertices: m.group_vertices,
                    scratch_gpu: 0,
                    work: PendingRasterWork::PackedIndirect {
                        args: args.clone(),
                        at,
                        count: 1,
                        draw_sig: draw_sig.clone(),
                    },
                });
                return true;
            }
            let slice_bytes = match work {
                ExpandedWork::Direct(groups) => {
                    if groups == 0 {
                        return true;
                    }
                    if groups > 65_535 {
                        once!(
                            groups,
                            "an expanded mesh dispatch exceeds the host group limit"
                        );
                        return false;
                    }
                    let raw = u64::from(groups) * u64::from(m.group_bytes);
                    if raw > 1 << 32 {
                        once!(
                            raw,
                            "an expanded mesh dispatch exceeds its shader's byte address space"
                        );
                        return false;
                    }
                    ((raw + 255) & !255).max(256)
                }
                ExpandedWork::Indirect { slice_bytes, .. } => slice_bytes,
                ExpandedWork::PackedIndirect { .. } => unreachable!(),
            };
            if slice_bytes <= commands.bytes {
                if self
                    .mesh_batch
                    .as_ref()
                    .is_some_and(|b| b.packed || b.cursor + slice_bytes > b.capacity)
                {
                    self.flush_mesh_batch(list);
                }
                if !self.bind_from(list, &m.expansion, true, false) {
                    return false;
                }
                if self.mesh_batch.is_none() {
                    let scratch = next_indirect_scratch(&mut self.mesh_pingpong, commands);
                    let scratch_gpu = unsafe { scratch.GetGPUVirtualAddress() };
                    self.ensure_scratch_writable(list, scratch, Some(commands));
                    let buffers = BatchBuffers::take();
                    self.mesh_batch = Some(MeshBatch {
                        scratch: scratch.clone(),
                        scratch_gpu,
                        capacity: commands.bytes,
                        cursor: 0,
                        packed: false,
                        packed_dispatch: None,
                        roots: buffers.roots,
                        table_meta: buffers.tables,
                        pending: buffers.pending,
                        replay: buffers.replay,
                    });
                }
                let batch = self.mesh_batch.as_mut().expect("open mesh batch");
                let slice_gpu = batch.scratch_gpu + batch.cursor;
                batch.cursor += slice_bytes;
                let l = &list.list;
                unsafe {
                    l.SetComputeRootUnorderedAccessView(m.uav, slice_gpu);
                    match work {
                        ExpandedWork::Direct(groups) => l.Dispatch(groups, 1, 1),
                        ExpandedWork::Indirect {
                            args, at, commands, ..
                        } => {
                            l.ExecuteIndirect(
                                &commands.dispatch,
                                1,
                                args,
                                at,
                                None::<&ID3D12Resource>,
                                0,
                            );
                        }
                        ExpandedWork::PackedIndirect { .. } => unreachable!(),
                    }
                }
                let raster_work = match work {
                    ExpandedWork::Direct(groups) => PendingRasterWork::Direct(groups),
                    ExpandedWork::Indirect { args, at, .. } => PendingRasterWork::Indirect {
                        args: args.clone(),
                        at,
                    },
                    ExpandedWork::PackedIndirect { .. } => unreachable!(),
                };
                let roots_start = batch.roots.len() as u32;
                let roots_len = self.graphics.len() as u16;
                batch.roots.extend_from_slice(&self.graphics);
                let tables_start = batch.table_meta.len() as u32;
                let tables_len = self.table_slots[0].len() as u16;
                for st in &self.table_slots[0] {
                    batch.table_meta.push((st.table, st.described));
                }
                batch.pending.push(PendingMeshDraw {
                    pipeline: self.pipeline,
                    quad_mask: self.quad_mask,
                    roots_start,
                    roots_len,
                    tables_start,
                    tables_len,
                    heaps: self.heaps,
                    stencil: self.stencil,
                    topology: self.topology,
                    topology_set: self.topology_set,
                    srv_slot: m.srv,
                    group_vertices: m.group_vertices,
                    scratch_gpu: slice_gpu,
                    work: raster_work,
                });
                return true;
            }
        }
        // Unbatched fallback for oversized single direct draws or `LARP_MESH_BATCH=0`.
        self.flush_mesh_batch(list);
        let local;
        let scratch = match work {
            ExpandedWork::Indirect { commands, .. } => commands.next_scratch(),
            ExpandedWork::PackedIndirect { scratch, .. } => scratch,
            ExpandedWork::Direct(groups) => {
                if groups == 0 {
                    return true;
                }
                if groups > 65_535 {
                    once!(
                        groups,
                        "an expanded mesh dispatch exceeds the host group limit"
                    );
                    return false;
                }
                let bytes = u64::from(groups) * u64::from(m.group_bytes);
                if bytes > 1 << 32 {
                    once!(
                        bytes,
                        "an expanded mesh dispatch exceeds its shader's byte address space"
                    );
                    return false;
                }
                if let Some(small) = direct_mesh_scratch(bytes) {
                    small
                } else if let Some(shared) = mesh_indirect().filter(|c| bytes <= c.bytes) {
                    shared.next_scratch()
                } else {
                    local = scratch(list, bytes);
                    let Some(s) = &local else {
                        return false;
                    };
                    s
                }
            }
        };
        if !self.bind_from(list, &m.expansion, true, false) {
            return false;
        }
        let l = &list.list;
        let gpu = unsafe { scratch.GetGPUVirtualAddress() };
        self.ensure_scratch_writable(list, scratch, mesh_indirect());
        unsafe {
            l.SetComputeRootUnorderedAccessView(m.uav, gpu);
            match work {
                ExpandedWork::Direct(groups) => l.Dispatch(groups, 1, 1),
                ExpandedWork::Indirect {
                    args, at, commands, ..
                } => {
                    l.ExecuteIndirect(&commands.dispatch, 1, args, at, None::<&ID3D12Resource>, 0);
                }
                ExpandedWork::PackedIndirect {
                    args,
                    at,
                    dispatch_sig,
                    ..
                } => {
                    l.ExecuteIndirect(dispatch_sig, 1, args, at, None::<&ID3D12Resource>, 0);
                }
            }
        }
        crate::barriers::mesh_scratch_barrier(list, scratch, true);
        let ready = self.prepare_for(list, false, true);
        if ready {
            let set_tri = self.host_topology != Some(4);
            unsafe {
                l.SetGraphicsRootShaderResourceView(m.srv, gpu);
                if set_tri {
                    l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(4));
                }
                match work {
                    ExpandedWork::Direct(groups) => l.DrawInstanced(m.group_vertices, groups, 0, 0),
                    ExpandedWork::Indirect {
                        args, at, commands, ..
                    } => l.ExecuteIndirect(
                        &commands.draw,
                        1,
                        args,
                        at + crate::mesh_batch::MESH_DRAW_OFFSET,
                        None::<&ID3D12Resource>,
                        0,
                    ),
                    ExpandedWork::PackedIndirect {
                        args, at, draw_sig, ..
                    } => l.ExecuteIndirect(
                        draw_sig,
                        1,
                        args,
                        at + crate::mesh_batch::MESH_PACKED_DRAW_OFFSET,
                        None::<&ID3D12Resource>,
                        0,
                    ),
                }
            }
            self.host_topology = Some(4);
            if self.topology_set {
                self.apply_topology(list);
            }
        }
        self.mark_scratch_read_by_vs(scratch);
        let _ = p;
        ready
    }

    fn ensure_scratch_writable(
        &mut self,
        list: &HostList,
        scratch: &ID3D12Resource,
        commands: Option<&MeshIndirect>,
    ) {
        let slot = commands.and_then(|c| c.slot_of(scratch));
        match self.mesh_pingpong.prepare_write(slot, pingpong_scratch_on()) {
            PingPongAction::Elide => {
                crate::barriers::smart_stats::PINGPONG_ELIDED
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            PingPongAction::EmitPair => {
                let cmds = commands.expect("pair action requires MeshIndirect");
                crate::barriers::mesh_scratch_barrier_pair(
                    list,
                    &cmds.scratches[0],
                    &cmds.scratches[1],
                );
                crate::barriers::smart_stats::PINGPONG_EMITTED
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            PingPongAction::EmitSingle => {
                crate::barriers::mesh_scratch_barrier(list, scratch, false);
                crate::barriers::smart_stats::PINGPONG_EMITTED
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }

    fn mark_scratch_read_by_vs(&mut self, scratch: &ID3D12Resource) {
        let slot = mesh_indirect().and_then(|c| c.slot_of(scratch));
        self.mesh_pingpong.mark_read_by_vs(slot);
    }
}

pub(super) fn pingpong_scratch_setting(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("0"))
}

fn next_indirect_scratch(
    pingpong: &mut PingPongState,
    commands: &'static MeshIndirect,
) -> &'static ID3D12Resource {
    if pingpong_scratch_on() {
        let slot = pingpong.take_slot();
        &commands.scratches[slot]
    } else {
        commands.next_scratch()
    }
}

fn pingpong_scratch_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        pingpong_scratch_setting(std::env::var("LARP_PINGPONG_SCRATCH").ok().as_deref())
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PingPongAction {
    Elide,
    EmitPair,
    EmitSingle,
}

/// Per-command-list Ping-Pong state for `MeshIndirect::scratches[0..2]`.
/// Starts dirty (`clean = [false, false]`) on every new/reset list so prior
/// command lists in the same `ExecuteCommandLists` call are always drained
/// before the first scratch write. Once a pair barrier drains both slots,
/// alternating `0 -> 1 -> 0 -> 1` elides every even batch's `VS->CS` stall.
#[derive(Default, Clone, Copy, Debug)]
pub(super) struct PingPongState {
    clean: [bool; 2],
    next: u8,
}

impl PingPongState {
    pub(super) fn reset(&mut self) {
        self.clean = [false, false];
        self.next = 0;
    }

    pub(super) fn take_slot(&mut self) -> usize {
        let s = (self.next & 1) as usize;
        self.next ^= 1;
        s
    }

    pub(super) fn prepare_write(&mut self, slot: Option<usize>, enabled: bool) -> PingPongAction {
        if !enabled {
            self.clean = [false, false];
            return PingPongAction::EmitSingle;
        }
        let Some(i) = slot else {
            return PingPongAction::EmitSingle;
        };
        if self.clean[i] {
            PingPongAction::Elide
        } else {
            // One pair barrier drains VS|CS for BOTH scratch slots.
            self.clean = [true, true];
            PingPongAction::EmitPair
        }
    }

    pub(super) fn mark_read_by_vs(&mut self, slot: Option<usize>) {
        if let Some(i) = slot {
            self.clean[i] = false;
        }
    }
}
fn mesh_batch_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LARP_MESH_BATCH").is_none_or(|v| v != "0"))
}

fn mesh_indirect_slice_bytes(group_bytes: u32, capacity: u64) -> u64 {
    let target = (u64::from(group_bytes) * 256).max(2 << 20);
    target.min(capacity)
}

#[derive(Clone, Copy)]
enum ExpandedWork<'a> {
    Direct(u32),
    Indirect {
        args: &'a ID3D12Resource,
        at: u64,
        commands: &'a MeshIndirect,
        slice_bytes: u64,
    },
    PackedIndirect {
        args: &'a ID3D12Resource,
        at: u64,
        scratch: &'a ID3D12Resource,
        dispatch_sig: &'a ID3D12CommandSignature,
        draw_sig: &'a ID3D12CommandSignature,
        est: u64,
    },
}

struct PendingPackedDispatch {
    pipeline: usize,
    quad_mask: Option<u64>,
    root_raw: usize,
    heaps: [usize; 2],
    roots_start: u32,
    roots_len: u16,
    tables_start: u32,
    tables_len: u16,
    args: ID3D12Resource,
    at: u64,
    count: u32,
    dispatch_sig: ID3D12CommandSignature,
}

enum PendingRasterWork {
    Direct(u32),
    Indirect {
        args: ID3D12Resource,
        at: u64,
    },
    PackedIndirect {
        args: ID3D12Resource,
        at: u64,
        count: u32,
        #[allow(dead_code)]
        draw_sig: ID3D12CommandSignature,
    },
}

struct PendingMeshDraw {
    pipeline: usize,
    quad_mask: Option<u64>,
    roots_start: u32,
    roots_len: u16,
    tables_start: u32,
    tables_len: u16,
    heaps: [usize; 2],
    stencil: Option<u32>,
    topology: u32,
    topology_set: bool,
    #[allow(dead_code)]
    srv_slot: u32,
    #[allow(dead_code)]
    group_vertices: u32,
    scratch_gpu: u64,
    work: PendingRasterWork,
}

// One empty set per recording thread. Never retain live command signatures,
// descriptor snapshots or resources across batches.
#[derive(Default)]
struct BatchBuffers {
    roots: Vec<Root>,
    tables: Vec<(u64, Described)>,
    pending: Vec<PendingMeshDraw>,
    replay: Vec<Root>,
}

thread_local! {
    static SPARE_BATCH: std::cell::Cell<Option<BatchBuffers>> = const { std::cell::Cell::new(None) };
}

impl BatchBuffers {
    fn take() -> Self {
        SPARE_BATCH.with(|slot| slot.take()).unwrap_or_default()
    }

    fn recycle(mut self) {
        self.roots.clear();
        self.tables.clear();
        self.pending.clear();
        self.replay.clear();
        let bytes = self.roots.capacity() * size_of::<Root>()
            + self.tables.capacity() * size_of::<(u64, Described)>()
            + self.pending.capacity() * size_of::<PendingMeshDraw>()
            + self.replay.capacity() * size_of::<Root>();
        if bytes <= 128 * 1024 {
            SPARE_BATCH.with(|slot| slot.set(Some(self)));
        }
    }
}

#[test]
fn empty_batch_storage_is_bounded_and_reused() {
    let mut storage = BatchBuffers::take();
    storage.tables.push((123, Described::None));
    let addr = storage.tables.as_ptr();
    storage.recycle();
    let mut reused = BatchBuffers::take();
    assert_eq!(addr, reused.tables.as_ptr());
    assert!(reused.tables.is_empty());
    reused.tables.reserve(131073 / size_of::<(u64, Described)>() + 1);
    reused.recycle();
    assert_eq!(BatchBuffers::take().tables.capacity(), 0);
}

#[test]
fn pingpong_scratch_elides_even_batch_barriers_and_preserves_hazards() {
    assert!(pingpong_scratch_setting(None));
    assert!(pingpong_scratch_setting(Some("1")));
    assert!(!pingpong_scratch_setting(Some("0")));
    assert!(!pingpong_scratch_setting(Some(" 0 ")));

    let mut pp = PingPongState::default();
    // Fresh list starts dirty: Batch 1 (slot 0) emits pair barrier draining [0, 1].
    let s0 = pp.take_slot();
    assert_eq!(s0, 0);
    assert_eq!(pp.prepare_write(Some(s0), true), PingPongAction::EmitPair);
    pp.mark_read_by_vs(Some(s0));

    // Batch 2 alternates to slot 1: still clean -> elide VS->CS barrier!
    let s1 = pp.take_slot();
    assert_eq!(s1, 1);
    assert_eq!(pp.prepare_write(Some(s1), true), PingPongAction::Elide);
    pp.mark_read_by_vs(Some(s1));

    // Batch 3 returns to slot 0 (dirty from Batch 1): emits pair barrier draining [0, 1].
    let s2 = pp.take_slot();
    assert_eq!(s2, 0);
    assert_eq!(pp.prepare_write(Some(s2), true), PingPongAction::EmitPair);
    pp.mark_read_by_vs(Some(s2));

    // Reusing the SAME dirty slot 0 (e.g. same mesh_pack overflow) NEVER elides.
    assert_eq!(pp.prepare_write(Some(0), true), PingPongAction::EmitPair);
    pp.mark_read_by_vs(Some(0));

    // Non-pingpong buffer (overflow / direct ring) always emits single barrier.
    assert_eq!(pp.prepare_write(None, true), PingPongAction::EmitSingle);

    // Resetting for a new list forces a fresh pair barrier before first write.
    pp.reset();
    assert_eq!(pp.prepare_write(Some(1), true), PingPongAction::EmitPair);

    // Kill-switch disabled always emits single barrier.
    assert_eq!(pp.prepare_write(Some(0), false), PingPongAction::EmitSingle);
    assert_eq!(pp.prepare_write(Some(1), false), PingPongAction::EmitSingle);
}

pub(super) struct MeshBatch {
    scratch: ID3D12Resource,
    scratch_gpu: u64,
    capacity: u64,
    cursor: u64,
    packed: bool,
    packed_dispatch: Option<PendingPackedDispatch>,
    replay: Vec<Root>,
    roots: Vec<Root>,
    table_meta: Vec<(u64, Described)>,
    pending: Vec<PendingMeshDraw>,
}

// SAFETY: D3D12 objects held in MeshBatch are free-threaded.
unsafe impl Send for MeshBatch {}

impl MeshBatch {
    fn flush_packed_dispatch(&mut self, l: &ID3D12GraphicsCommandList) {
        if let Some(pd) = self.packed_dispatch.take() {
            // SAFETY: open command list with `self.scratch` UAV barrier completed and compute state bound.
            unsafe {
                l.ExecuteIndirect(
                    &pd.dispatch_sig,
                    pd.count,
                    &pd.args,
                    pd.at,
                    None::<&ID3D12Resource>,
                    0,
                );
            }
        }
    }
}

struct MeshIndirect {
    scratches: [ID3D12Resource; 2],
    turn: std::sync::atomic::AtomicUsize,
    bytes: u64,
    dispatch: ID3D12CommandSignature,
    draw: ID3D12CommandSignature,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for MeshIndirect {}
unsafe impl Sync for MeshIndirect {}

impl MeshIndirect {
    fn next_scratch(&self) -> &ID3D12Resource {
        let i = self.turn.fetch_add(1, Ordering::Relaxed) & 1;
        &self.scratches[i]
    }

    fn slot_of(&self, scratch: &ID3D12Resource) -> Option<usize> {
        let raw = scratch.as_raw();
        if raw == self.scratches[0].as_raw() {
            Some(0)
        } else if raw == self.scratches[1].as_raw() {
            Some(1)
        } else {
            None
        }
    }
}

fn direct_mesh_scratch(bytes: u64) -> Option<&'static ID3D12Resource> {
    const RING_BYTES: u64 = 4 << 20;
    const SLOTS: usize = 4;
    if bytes > RING_BYTES {
        return None;
    }
    static SLOTS_BUF: [std::sync::OnceLock<Option<ID3D12Resource>>; SLOTS] =
        [const { std::sync::OnceLock::new() }; SLOTS];
    static TURN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let slot = TURN.fetch_add(1, Ordering::Relaxed) & (SLOTS - 1);
    SLOTS_BUF[slot]
        .get_or_init(|| {
            let b = crate::host::host()?.uav_buffer(crate::hostmem::Pool::Bind, RING_BYTES)?;
            crate::host::name(&b, || format!("expanded direct mesh ring {slot}"));
            Some(b)
        })
        .as_ref()
}

fn mesh_indirect() -> Option<&'static MeshIndirect> {
    static MADE: std::sync::OnceLock<Option<MeshIndirect>> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        let dispatch = host_signature_cloned(2, 12)?;
        let draw = host_signature_cloned(0, 16)?;
        let mb = std::env::var("LARP_MESH_EXPANSION_MB")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(192)
            .clamp(2, 1024);
        let per_mb = (mb / 2).max(1);
        let bytes = per_mb << 20;
        let host = crate::host::host()?;
        let s0 = host.uav_buffer(crate::hostmem::Pool::Bind, bytes)?;
        crate::host::name(&s0, || format!("expanded indirect mesh 0 ({per_mb} MiB)"));
        let s1 = host.uav_buffer(crate::hostmem::Pool::Bind, bytes)?;
        crate::host::name(&s1, || format!("expanded indirect mesh 1 ({per_mb} MiB)"));
        Some(MeshIndirect {
            scratches: [s0, s1],
            turn: std::sync::atomic::AtomicUsize::new(0),
            bytes,
            dispatch,
            draw,
        })
    })
    .as_ref()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShadowMeshPolicy {
    skip_all: bool,
    keep_near: Option<u32>,
    skip_1536: bool,
}

impl ShadowMeshPolicy {
    const KEEP_ALL: Self = Self {
        skip_all: false,
        keep_near: None,
        skip_1536: false,
    };

    fn active(self) -> bool {
        self.skip_all || self.keep_near.is_some() || self.skip_1536
    }

    fn should_skip(self, tex_w: u32, tex_h: u32, array_size: u32, tile: u32, cascade_idx: u32) -> bool {
        if self.skip_all {
            return true;
        }
        if self.skip_1536 && tex_w == 1536 && tex_h == 1536 {
            return true;
        }
        // Matches all sun cascade layouts (including 512x512x4 / 256x256x4 /
        // 512x2048 / 1024x1024 2x2 when sun_shadow_tile_cap=512), while
        // excluding 6-slice local-light cube maps.
        crate::shadow_rendering::is_sun_cascade_atlas(tex_w, tex_h, array_size, tile)
            && self.keep_near.is_some_and(|keep| cascade_idx >= keep)
    }
}

fn parse_shadow_mesh_policy(raw: &str) -> ShadowMeshPolicy {
    let mut policy = ShadowMeshPolicy::KEEP_ALL;
    for part in raw
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
    {
        match part.as_str() {
            "0" | "off" | "false" | "none" => return ShadowMeshPolicy::KEEP_ALL,
            "1" | "all" | "true" | "on" => policy.skip_all = true,
            "far" | "near" | "smart" => policy.keep_near = Some(2),
            "pascal" => {
                policy.keep_near = Some(1);
                policy.skip_1536 = true;
            }
            "no1536" | "cut1536" => policy.skip_1536 = true,
            _ => {
                if let Some(n) = part
                    .strip_prefix("keep=")
                    .or_else(|| part.strip_prefix("near="))
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    if n == 0 {
                        policy.skip_all = true;
                    } else {
                        policy.keep_near = Some(n);
                    }
                }
            }
        }
    }
    policy
}
