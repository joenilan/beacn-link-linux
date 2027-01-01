//! One window without its program or any thread, for comparison with the Blood
//! engine in `engine/`. Every step goes through the worker's and the bridge's
//! own code, in their order. Only `examples/engine_drive.rs` uses it.
use super::*;
use crate::link::fill;

pub struct Probe {
    bridge: Bridge,
    queue: mpsc::Receiver<LinkCommand>,
    session: Session,
    client: Client,
    encoder: Encoder,
    ends: [UnixDatagram; 6],
    view: LinkView,
    outputs: OutputOwner,
    hidden: BTreeSet<String>,
    shortcut: Shortcut,
}

fn packets(socket: &UnixDatagram) -> Vec<Vec<u8>> {
    let mut all = vec![];
    let mut b = [0; 70_000];
    while let Ok(n) = socket.recv(&mut b) {
        all.push(b[..n].to_vec());
    }
    all
}

impl Probe {
    pub fn new(hidden: BTreeSet<String>) -> Self {
        let pairs: [_; 3] = std::array::from_fn(|_| UnixDatagram::pair().unwrap());
        let ends = pairs.into_iter().flat_map(|(a, b)| [a, b]).collect::<Vec<_>>();
        for end in &ends {
            end.set_nonblocking(true).unwrap();
        }
        let (outputs, menu) = menu::Menu::pair(&hidden);
        let (shortcut, endpoint) = Shortcut::pair();
        endpoint.require_activation();
        let (tx, queue) = mpsc::sync_channel(4);
        let mut encoder = Encoder::for_control();
        encoder.set_hidden(menu.initial());
        Self {
            bridge: Bridge { shortcut: endpoint, latest: Default::default(), tx, stop: Default::default() },
            queue,
            session: Session::default(),
            client: Client { menu: Some(menu), ..Default::default() },
            encoder,
            ends: ends.try_into().unwrap(),
            view: LinkView { graph_epoch: 1, ..Default::default() },
            outputs,
            hidden,
            shortcut,
        }
    }

    /// One round of both loops. Returns the snapshot and the answers.
    pub fn step(&mut self, service: &mut LinkService) -> (Vec<u8>, Vec<Vec<u8>>) {
        if !self.session.waiting(Some(service)) {
            self.session.refresh_undo(service);
            fill(&mut self.view, service);
            self.view.guarded_undo = self.session.undo_id();
            let now = Arc::new(self.view.clone());
            *self.bridge.latest.lock().unwrap() = now.clone();
            self.session.published(true, Some(&now));
        }
        let view = self.view.clone();
        self.outputs.poll(
            &mut self.hidden,
            || Arc::new(view),
            |all, name, hide| {
                let _ = if hide { all.insert(name.into()) } else { all.remove(name) };
                Ok(())
            },
        );
        let [feed, feed_end, control, control_end, ..] = &self.ends;
        self.bridge.exchange(feed, control, &mut self.client, &mut self.encoder, Instant::now()).unwrap();
        while let Ok(command) = self.queue.try_recv() {
            let LinkCommand::GuardedMap(request) = command else { unreachable!() };
            if request.is_desktop() {
                // Nothing connects or pauses here, so it can't be confirmed.
                if self.session.desktop_command(&request, &self.view).is_some() {
                    request.desktop_published(Some(&Arc::new(self.view.clone())));
                }
            } else {
                self.session.start(request, &self.view, Some(service));
            }
        }
        (packets(feed_end).pop().unwrap(), packets(control_end))
    }

    pub fn ask(&self, packet: &[u8]) {
        self.ends[3].send(packet).unwrap();
    }

    pub fn working(&self) -> bool {
        self.session.pending.is_some()
    }

    pub fn interrupt(&mut self, service: &mut LinkService) {
        self.session.interrupt(Some(service));
    }

    /// A request as the window would send it, or one that is a little wrong.
    pub fn random_request(&self, below: &mut dyn FnMut(u64) -> u64) -> [u8; 44] {
        let mut b = [0; 44];
        b[..4].copy_from_slice(b"LXC1");
        let (revision, view) = self.client.frames.back().unwrap();
        let old = &self.client.frames[below(self.client.frames.len() as u64) as usize];
        let (quoted, view) = if below(6) == 0 { (old.0, &old.1) } else { (*revision, view) };
        let layout = crate::link::monitor::layout(view);
        let beyond = u64::from(below(20) == 0);
        let page = below(layout.banks.len() as u64 + beyond) as usize;
        let bank = layout.banks.get(page).unwrap_or(&layout.banks[0]);
        let row = |below: &mut dyn FnMut(u64) -> u64| match bank.apps.len() as u64 {
            0 => 1 + below(40) as u32,
            n => view.map.row(&bank.apps[below(n) as usize].0.key),
        };
        let device = match bank.devices.len() as u64 {
            0 => 1 + below(40) as u32,
            n => view.map.output(bank.devices[below(n) as usize]),
        };
        b[6] = page as u8;
        let mut token = 0;
        b[4] = match below(20) {
            0..=7 => {
                let count = below(4) as usize;
                b[5] = count as u8;
                b[7] = u8::from(count == 0);
                for i in 0..count {
                    b[28 + i * 4..32 + i * 4].copy_from_slice(&row(below).to_le_bytes());
                }
                match below(5) {
                    0 => 0,
                    1 => 1 + below(4) as u8,
                    2 => 7,
                    _ => { token = device; 5 }
                }
            }
            8 | 9 => 8,
            10 | 11 => { let studio = below(3) == 0; token = if studio { 0 } else { device }; 9 + 2 * u8::from(studio) + below(2) as u8 }
            12 => { let studio = below(3) == 0; token = if studio { 0 } else { device }; 13 + u8::from(studio) }
            13 | 14 => { token = 1 + below(4) as u32; b[6] = 0; 15 + below(2) as u8 }
            15 | 16 => { token = device; 17 + below(2) as u8 }
            17 | 18 => { token = row(below); 19 + below(2) as u8 }
            _ => 21 + below(2) as u8,
        };
        if matches!(b[4], 11 | 12 | 14) && below(8) != 0 {
            b[6] = 0;
        }
        if (15..=20).contains(&b[4]) {
            b[5] = match b[4] { 15 | 17 => below(62) as u8, 19 => below(102) as u8, _ => below(2) as u8 };
        }
        if b[4] >= 21 {
            b[6] = 0;
        }
        let id = self.client.last + if below(25) == 0 { below(3) } else { 1 };
        b[8..16].copy_from_slice(&id.to_le_bytes());
        b[16..24].copy_from_slice(&quoted.to_le_bytes());
        b[24..28].copy_from_slice(&token.to_le_bytes());
        if b[4] == 8 {
            b[6] = 0;
            b[16..24].copy_from_slice(&self.client.undo.unwrap_or(below(9)).to_le_bytes());
            b[28..36].copy_from_slice(&quoted.to_le_bytes());
        }
        if below(25) == 0 {
            b[4 + below(40) as usize] ^= 1 << below(8);
        }
        b
    }

    // ---------- the Sound map and focus ----------
    pub fn toggle(&self, token: &str, linked: bool, now: Instant) -> bool {
        let mut token = (!token.is_empty()).then(|| token.to_owned());
        self.shortcut.with(|s| s.route(&mut token, linked, now))
    }

    pub fn show(&self, token: &str, now: Instant) -> bool {
        self.shortcut.with(|s| {
            // The primary keeps a Show until the window has drawn itself.
            if !s.activation.ready() {
                return false;
            }
            s.activation.show((!token.is_empty()).then(|| token.to_owned()), s.turn, now);
            true
        })
    }

    /// The Rust primary opens its own map after a failure. There, a button
    /// press and a failure look alike, and here only the press counts.
    pub fn report(&self, kind: u8, parity: u8) {
        self.shortcut.with(|s| {
            let button = s.button;
            s.report(kind, parity);
            if kind == 4 {
                s.button = button;
            }
            true
        });
    }

    pub fn hear(&mut self, packet: &[u8], now: Instant) -> Vec<Vec<u8>> {
        self.ends[5].send(packet).unwrap();
        let mut state = self.bridge.shortcut.0.lock().unwrap();
        state.activation.pump(&self.ends[4], now).unwrap();
        if state.activation.ready() && !self.client.desktop {
            self.encoder.enable_desktop();
            self.client.desktop = true;
        }
        drop(state);
        packets(&self.ends[5])
    }

    pub fn focus(&self) -> String {
        let mut s = self.bridge.shortcut.0.lock().unwrap();
        let map = match s.peer { shortcut::Peer::Starting => 0, shortcut::Peer::Ready => 1, shortcut::Peer::Native => 2 };
        let button = std::mem::take(&mut s.button);
        format!("{}{}{map}{}{}", s.activation.ready() as u8, s.active() as u8, s.parity, button as u8)
    }
}
