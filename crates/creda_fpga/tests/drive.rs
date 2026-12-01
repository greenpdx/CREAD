//! A design driven through its registers: directly on the stand-in, over
//! the line protocol to a stand-in served, and CReda's program for the
//! instance on a file standing in for the FPGA's BAR.

use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use creda_fpga::drive::{
    Access, Bus, Device, INSTANCE_PROGRAM, LineBus, Reading, accesses_of, hex_of, line_of, serve,
    words_of,
};
use creda_fpga::stand::Stand;
use creda_fpga::{ID, REG_ID, REG_STATUS};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Wide and narrow ports, a register that counts, and a word over 32 bits.
const DESIGN: &str = "module t (input clk, input [39:0] a, input [3:0] b, output [39:0] y, output reg [7:0] count, output [2:0] narrow);\n\
  assign y = a ^ {10{b}};\n\
  assign narrow = a[2:0];\n\
  initial count = 0;\n\
  always @(posedge clk) count <= count + b;\n\
endmodule\n";

fn stand() -> Stand {
    Stand::new(&[("t.v".to_owned(), DESIGN.to_owned())], None).unwrap()
}

fn output<'a>(reading: &'a Reading, name: &str) -> &'a [u32] {
    &reading
        .outputs
        .iter()
        .find(|(each, _)| each == name)
        .unwrap()
        .1
}

/// The same script, through any bus: what it should give, by hand.
fn drive(bus: impl Bus) {
    let stand_map = stand().map;
    let mut device = Device::new(bus, &stand_map).unwrap();
    assert_eq!(device.top, "t");
    let a = words_of(40, "0xab_1234_5678").unwrap();
    assert_eq!(a, [0x1234_5678, 0xab]);
    let reading = device
        .io(&[("a".into(), a), ("b".into(), vec![3])], 0)
        .unwrap();
    // y = a ^ 0x33..: the high word cut to its 8 bits.
    assert_eq!(
        output(&reading, "y"),
        [0x1234_5678 ^ 0x3333_3333, 0xab ^ 0x33]
    );
    assert_eq!(output(&reading, "narrow"), [0]);
    assert_eq!((output(&reading, "count"), reading.cycles), (&[0][..], 0));
    // Five cycles: 5 x 3.
    let reading = device.io(&[], 5).unwrap();
    assert_eq!((output(&reading, "count"), reading.cycles), (&[15][..], 5));
    // A write and a step in one: the step takes the new b.
    let reading = device
        .io(
            &[
                ("b".into(), vec![1]),
                ("a".into(), words_of(40, "7").unwrap()),
            ],
            2,
        )
        .unwrap();
    assert_eq!(
        (
            output(&reading, "count"),
            output(&reading, "narrow"),
            reading.cycles
        ),
        (&[17][..], &[7][..], 7)
    );
    // What is not an input, and too many words.
    assert_eq!(
        device.io(&[("count".into(), vec![1])], 0).unwrap_err(),
        "`t` has no input `count`"
    );
    assert!(
        device
            .io(&[("b".into(), vec![1, 2])], 0)
            .unwrap_err()
            .contains("too many")
    );
}

#[test]
fn a_design_is_driven_on_the_stand_in() {
    drive(stand());
}

#[test]
fn a_design_is_driven_over_the_line_protocol() {
    let (to_reader, to_writer) = std::io::pipe().unwrap();
    let (from_reader, mut from_writer) = std::io::pipe().unwrap();
    let server = std::thread::spawn(move || {
        let mut stand = stand();
        serve(&mut stand, &mut BufReader::new(to_reader), &mut from_writer).unwrap();
    });
    let mut bus = LineBus {
        to: to_writer,
        from: BufReader::new(from_reader),
    };
    // A line it does not take is answered, and it goes on.
    writeln!(bus.to, "x 1").unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(&mut bus.from, &mut line).unwrap();
    assert_eq!(line, "e `x 1` is not r A, w A V or p A M V\n");
    drive(bus);
    server.join().unwrap();
}

#[test]
fn a_batch_is_a_line_and_back() {
    let batch = [
        Access::Read(0x18),
        Access::Write(0x100, 0xdead_beef),
        Access::Wait {
            address: 0x18,
            mask: 1,
            value: 0,
        },
    ];
    let line = line_of(&batch);
    assert_eq!(line, "r 18;w 100 deadbeef;p 18 1 0");
    assert_eq!(accesses_of(&line).unwrap(), batch);
    assert!(accesses_of("w 100").is_err() && accesses_of("r zz").is_err());
}

#[test]
fn values_are_read_and_written_as_words() {
    assert_eq!(words_of(8, "0xff").unwrap(), [0xff]);
    assert_eq!(words_of(8, "255").unwrap(), [0xff]);
    assert_eq!(
        words_of(64, "#18446744073709551615").unwrap(),
        [u32::MAX, u32::MAX]
    );
    assert_eq!(words_of(65, "0x1_0000_0000_0000_0000").unwrap(), [0, 0, 1]);
    for (width, text) in [
        (8, "0x100"),
        (8, "256"),
        (3, "0xf"),
        (32, "0x1_0000_0000"),
        (4, "0x"),
        (4, "zz"),
    ] {
        assert!(words_of(width, text).is_err(), "{width} {text}");
    }
    assert_eq!(hex_of(&[0x1234_5678, 0xab]), "0xab12345678");
    assert_eq!(hex_of(&[0, 0]), "0x0");
}

/// The instance's program, on a file of 4 KiB in place of the BAR.
struct Program {
    child: std::process::Child,
    bus: LineBus<std::process::ChildStdin, BufReader<std::process::ChildStdout>>,
}

fn program(name: &str, words: &[(u32, u32)]) -> Program {
    let dir = root().join("target/fpga/program").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut bar = vec![0u8; 4096];
    for (address, word) in words {
        bar[*address as usize..*address as usize + 4].copy_from_slice(&word.to_le_bytes());
    }
    std::fs::write(dir.join("bar"), bar).unwrap();
    std::fs::write(dir.join("creda_fpga.py"), INSTANCE_PROGRAM).unwrap();
    let mut child = Command::new("python3")
        .arg("-I")
        .arg(dir.join("creda_fpga.py"))
        .arg("--bar")
        .arg(dir.join("bar"))
        .args(["--timeout", "0.2", "--active"])
        .arg(dir.join("active"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let bus = LineBus {
        to: child.stdin.take().unwrap(),
        from: BufReader::new(child.stdout.take().unwrap()),
    };
    Program { child, bus }
}

#[test]
fn the_instance_program_speaks_the_line_protocol() {
    let mut program = program("speaks", &[(REG_ID, ID)]);
    let bus = &mut program.bus;
    assert_eq!(bus.batch(&[Access::Read(REG_ID)]).unwrap(), [ID]);
    assert_eq!(
        bus.batch(&[
            Access::Write(0x104, 0xdead_beef),
            Access::Read(0x104),
            Access::Read(0x100)
        ])
        .unwrap(),
        [0, 0xdead_beef, 0]
    );
    // A wait that holds at once, and one that never does.
    assert_eq!(
        bus.batch(&[Access::Wait {
            address: REG_STATUS,
            mask: 1,
            value: 0
        }])
        .unwrap(),
        [0]
    );
    let error = bus
        .batch(&[Access::Wait {
            address: 0x104,
            mask: 0xff,
            value: 0,
        }])
        .unwrap_err();
    assert_eq!(error, "waited 0.2s for 104: it is deadbeef");
    // It goes on after; and was marked busy.
    assert_eq!(bus.batch(&[Access::Read(0x104)]).unwrap(), [0xdead_beef]);
    writeln!(bus.to, "q").unwrap();
    assert!(program.child.wait().unwrap().success());
    assert!(root().join("target/fpga/program/speaks/active").exists());
    // What it wrote is in the file, as in the BAR.
    let bar = std::fs::read(root().join("target/fpga/program/speaks/bar")).unwrap();
    assert_eq!(bar[0x104..0x108], 0xdead_beef_u32.to_le_bytes());
}

#[test]
fn a_device_that_is_not_creda_s_is_said() {
    let program = program("not", &[]);
    let error = Device::new(program.bus, &stand().map).err().unwrap();
    assert_eq!(
        error,
        "what is there is not a design of CReda's: its id is 0x0, not 0x43524441 (\"CRDA\")"
    );
}

/// Answers from a script, as a program far off would give them.
struct Canned(Vec<Vec<u32>>);

impl Bus for Canned {
    fn batch(&mut self, accesses: &[Access]) -> Result<Vec<u32>, String> {
        let answers = self.0.remove(0);
        assert_eq!(answers.len(), accesses.len());
        Ok(answers)
    }
}

#[test]
fn the_cycles_are_read_whole() {
    let map = stand().map;
    // Over 2^32 cycles: the high word counts.
    let outputs: usize = 2 + 1 + 1;
    let mut answers = vec![0; 1 + outputs + 2];
    answers[outputs + 1] = 7;
    answers[outputs + 2] = 1;
    let mut device = Device::new(Canned(vec![vec![ID], answers]), &map).unwrap();
    assert_eq!(device.io(&[], 0).unwrap().cycles, (1 << 32) + 7);
}

#[test]
fn an_answer_short_of_its_batch_is_said() {
    let mut bus = LineBus {
        to: Vec::new(),
        from: std::io::Cursor::new("1 2\n"),
    };
    let error = bus
        .batch(&[Access::Read(0), Access::Read(4), Access::Read(8)])
        .unwrap_err();
    assert_eq!(error, "the FPGA's program gave 2 answers to 3");
    assert_eq!(String::from_utf8(bus.to).unwrap(), "r 0;r 4;r 8\n");
}
