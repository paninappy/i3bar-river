use wayrs_client::EventCtx;

use super::*;

pub struct OutputStatus {
    output: WlOutput,
    ipc_output: ZdwlIpcOutputV2,
    focused_tags: u32,
    urgent_tags: u32,
    active_tags: u32,
    layout_name: Option<String>,
}

// dwl ipc info provider
// works for both dwl and mangowc
pub struct DwlInfoProvider {
    ipc_manager: ZdwlIpcManagerV2,
    max_tag: u8,
    output_ipcs: Vec<OutputStatus>,
}

impl DwlInfoProvider {
    pub fn bind(conn: &mut Connection<State>, config: &WmConfig) -> Option<Self> {
        let ipc_manager: ZdwlIpcManagerV2 = conn.bind_singleton_with_cb(2, ipc_manager_cb).ok()?;

        Some(Self {
            ipc_manager,
            max_tag: config.dwl.max_tag.unwrap_or(0),
            output_ipcs: Vec::new(),
        })
    }
}

impl WmInfoProvider for DwlInfoProvider {
    fn register(&self, _: &mut EventLoop) {}

    fn new_ouput(&mut self, conn: &mut Connection<State>, output: &Output) {
        let ipc_output = self
            .ipc_manager
            .get_output_with_cb(conn, output.wl, ipc_output_cb);
        self.output_ipcs.push(OutputStatus {
            output: output.wl,
            ipc_output,
            focused_tags: 0,
            urgent_tags: 0,
            active_tags: 0,
            layout_name: None,
        });
    }

    fn output_removed(&mut self, conn: &mut Connection<State>, output: &Output) {
        let index = self
            .output_ipcs
            .iter()
            .position(|s| s.output == output.wl)
            .unwrap();
        let output_ipc = self.output_ipcs.swap_remove(index);
        output_ipc.ipc_output.release(conn);
    }

    fn get_tags(&self, output: &Output) -> Vec<Tag> {
        let Some(output_ipc) = self.output_ipcs.iter().find(|s| s.output == output.wl) else {
            return Vec::new();
        };
        (1..=u8::min(self.max_tag, 32))
            .map(|tag| Tag {
                id: tag as u32,
                name: tag.to_string(),
                is_focused: output_ipc.focused_tags & (1 << (tag - 1)) != 0,
                is_active: output_ipc.active_tags & (1 << (tag - 1)) != 0,
                is_urgent: output_ipc.urgent_tags & (1 << (tag - 1)) != 0,
            })
            .collect()
    }

    fn get_layout_name(&self, output: &Output) -> Option<String> {
        let status = self.output_ipcs.iter().find(|s| s.output == output.wl)?;
        status.layout_name.clone()
    }

    fn get_mode_name(&self, _: &Output) -> Option<String> {
        None
    }

    fn click_on_tag(
        &mut self,
        conn: &mut Connection<State>,
        output: &Output,
        _seat: WlSeat, // i guess dwl doesn't use seats for ipc at all
        tag_id: Option<u32>,
        btn: PointerBtn,
    ) {
        let status = self
            .output_ipcs
            .iter()
            .find(|s| s.output == output.wl)
            .unwrap();
        match btn {
            PointerBtn::Left => {
                if let Some(tag_id) = tag_id {
                    // NOTE: toggle_tagset (third argument) is unused in mangowc so i don't understand what it does exactly
                    status.ipc_output.set_tags(conn, 1u32 << (tag_id - 1), 0);
                }
            }
            PointerBtn::Right => {
                if let Some(tag_id) = tag_id {
                    status
                        .ipc_output
                        .set_tags(conn, status.focused_tags | 1u32 << (tag_id - 1), 0);
                }
            }
            PointerBtn::WheelUp => {
                status
                    .ipc_output
                    .set_tags(conn, status.focused_tags >> 1, 0);
            }
            PointerBtn::WheelDown => {
                status
                    .ipc_output
                    .set_tags(conn, status.focused_tags << 1, 0);
            }
            _ => (),
        }
    }
}

fn ipc_manager_cb(ctx: EventCtx<State, ZdwlIpcManagerV2>) {
    let dwl = ctx.state.shared_state.get_dwl().unwrap();

    use zdwl_ipc_manager_v2::Event;
    match ctx.event {
        Event::Tags(count) => {
            if dwl.max_tag == 0 {
                dwl.max_tag = count as u8;
            }
        }
        Event::Layout(_) => (), // unused
    }
}

fn ipc_output_cb(ctx: EventCtx<State, ZdwlIpcOutputV2>) {
    let dwl = ctx.state.shared_state.get_dwl().unwrap();
    let status = dwl
        .output_ipcs
        .iter_mut()
        .find(|s| s.ipc_output == ctx.proxy)
        .unwrap();

    let output = status.output;

    use zdwl_ipc_output_v2::{Event, TagArgs, TagState};
    match ctx.event {
        Event::Tag(TagArgs {
            tag,
            state,
            clients,
            ..
        }) => {
            // tag update
            match state {
                TagState::None => {
                    if clients > 0 {
                        status.active_tags |= 1 << tag;
                    } else {
                        status.active_tags &= !(1 << tag);
                    }
                    status.focused_tags &= !(1 << tag);
                }
                TagState::Active => status.focused_tags |= 1 << tag,
                TagState::Urgent => status.urgent_tags |= 1 << tag,
            }

            ctx.state.tags_updated(ctx.conn, Some(output));
        }
        Event::LayoutSymbol(layout) => {
            // layout name
            status.layout_name = Some(layout.to_string_lossy().into());
            ctx.state.layout_name_updated(ctx.conn, Some(output));
        }
        _ => (),
    }
}
