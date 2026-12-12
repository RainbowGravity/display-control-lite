use anyhow::{bail, Context, Result};
use mc_hid::{protocol, Cmd, Monitor};

const USAGE: &str = "monctl — monitor control over USB HID

USAGE:
  monctl list                 list supported HID devices
  monctl info                 model, firmware, panel
  monctl get <command>        read a value (e.g. Brightness)
  monctl set <command> <n>    write a value
  monctl dump                 read every readable command
  monctl raw <ascii>          send a raw frame, \\r appended (e.g. 5800400)
  monctl led                  current lighting effect
  monctl led <effect> [RRGGBB] [save]
                              set effect id (0 off, 1 static, 26 rainbow…) and colour of all LEDs;
                              'save' also stores it in the LED controller's flash
  monctl commands             list known commands";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["list"] => {
            for d in mc_hid::enumerate()? {
                println!("{:04X}:{:04X}  {}  {}", d.vid, d.pid, d.serial, d.path);
            }
        }
        ["commands"] => {
            for c in Cmd::ALL {
                let s = c.spec();
                let rw = match (s.get.is_some(), s.set.is_some()) {
                    (true, true) => "rw",
                    (true, false) => "r ",
                    (false, true) => " w",
                    _ => "  ",
                };
                println!("{rw} {:<36} {:?}", s.name, s.encoding);
            }
        }
        ["info"] => {
            let m = Monitor::open_first()?;
            let i = &m.identity;
            println!("Model:     {} (#{})", i.model, i.model_index);
            println!("Firmware:  {}", i.firmware);
            println!("Protocol:  V{}", i.uart_version);
            println!("Panel:     {}", i.panel);
            println!("Serial:    {}", i.serial);
        }
        ["get", name] => {
            let m = Monitor::open_first()?;
            println!("{}", m.get(cmd(name)?)?);
        }
        ["set", name, v] => {
            let m = Monitor::open_first()?;
            let v: u32 = v.parse().context("value must be a number")?;
            m.set(cmd(name)?, v)?;
            println!("ok");
        }
        ["dump"] => {
            let m = Monitor::open_first()?;
            for c in Cmd::ALL.iter().filter(|c| c.spec().get.is_some()) {
                let s = c.spec();
                match m.raw(s.get.unwrap()) {
                    Ok(r) => {
                        let v = protocol::decode_value(&s, &r).map(|v| v.to_string()).unwrap_or_default();
                        println!("{:<36} {:>9}  {}", s.name, v, show(&r));
                    }
                    Err(e) => println!("{:<36} {:>9}  ({e})", s.name, "-"),
                }
            }
        }
        ["raw", frame] => {
            let m = Monitor::open_first()?;
            let mut f = frame.as_bytes().to_vec();
            f.push(b'\r');
            println!("{}", show(&m.raw(&f)?));
        }
        ["led"] => {
            let m = Monitor::open_first()?;
            let e = m.led_effect()?;
            let name = mc_hid::led::EFFECTS.iter().find(|x| x.0 == e).map_or("?", |x| x.1);
            println!("{e} ({name})");
        }
        ["led", effect, rest @ ..] => {
            let effect: u8 = effect.parse().context("effect id")?;
            let save = rest.contains(&"save");
            let rgb = match rest.iter().find(|r| r.len() == 6) {
                Some(h) => {
                    let v = u32::from_str_radix(h, 16).context("RRGGBB")?;
                    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
                }
                None => [0xFF, 0, 0],
            };
            let m = Monitor::open_first()?;
            m.set_led(&mc_hid::led::frame(effect, &[rgb; mc_hid::led::LED_COUNT], save))?;
            println!("ok");
        }
        _ => bail!("{USAGE}"),
    }
    Ok(())
}

fn cmd(name: &str) -> Result<Cmd> {
    Cmd::from_name(name).with_context(|| format!("unknown command '{name}' (see `monctl commands`)"))
}

fn show(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == b'\r').map_or(b.len(), |p| p + 1);
    b[..end]
        .iter()
        .map(|&c| match c {
            b'\r' => "\\r".to_string(),
            32..=126 => (c as char).to_string(),
            _ => format!("\\x{c:02x}"),
        })
        .collect()
}
