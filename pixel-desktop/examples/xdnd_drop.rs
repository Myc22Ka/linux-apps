//! Test tool: drops a file on a window with the XDND protocol, without touching the pointer.
//! xdnd_drop WINDOW X Y URI copy|move|both
use x11rb::{connection::Connection, protocol::{xproto::*, Event}, wrapper::ConnectionExt as _};
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn main() -> R<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let to = u32::from_str_radix(a[0].trim_start_matches("0x"), 16)?;
    let (x, y): (u32, u32) = (a[1].parse()?, a[2].parse()?);
    let (c, n) = x11rb::connect(None)?;
    let s = &c.setup().roots[n];
    let me = c.generate_id()?;
    c.create_window(0, me, s.root, -10, -10, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?;
    let atom = |n: &str| -> R<u32> { Ok(c.intern_atom(false, n.as_bytes())?.reply()?.atom) };
    let (sel, uri, copy, mv) = (atom("XdndSelection")?, atom("text/uri-list")?, atom("XdndActionCopy")?, atom("XdndActionMove")?);
    let (status, finished) = (atom("XdndStatus")?, atom("XdndFinished")?);
    let acts: &[u32] = match a[4].as_str() { "copy" => &[copy], "move" => &[mv], _ => &[copy, mv] };
    c.change_property32(PropMode::REPLACE, me, atom("XdndActionList")?, AtomEnum::ATOM, acts)?;
    c.set_selection_owner(me, sel, 0u32)?;
    let send = |t: u32, d: [u32; 5]| -> R<()> { c.send_event(false, to, EventMask::NO_EVENT, ClientMessageEvent::new(32, to, t, d))?; c.flush()?; Ok(()) };
    send(atom("XdndEnter")?, [me, 5 << 24, uri, 0, 0])?;
    let (pos, drop) = (atom("XdndPosition")?, atom("XdndDrop")?);
    send(pos, [me, 0, x << 16 | y, 0, acts[0]])?;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while std::time::Instant::now() < end {
        match c.poll_for_event()? {
            Some(Event::ClientMessage(e)) if e.type_ == status => { println!("accepted={}", e.data.as_data32()[1] & 1); send(drop, [me, 0, 0, 0, 0])? }
            Some(Event::ClientMessage(e)) if e.type_ == finished => { println!("finished"); return Ok(()) }
            Some(Event::SelectionRequest(e)) => {
                c.change_property8(PropMode::REPLACE, e.requestor, e.property, uri, format!("{}\r\n", a[3]).as_bytes())?;
                c.send_event(false, e.requestor, EventMask::NO_EVENT, SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0,
                    time: e.time, requestor: e.requestor, selection: e.selection, target: e.target, property: e.property })?;
                c.flush()?;
            }
            _ => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
    Err("timeout".into())
}
