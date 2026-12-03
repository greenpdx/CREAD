//! `lay_out` on a module with a net that something drives and nothing reads:
//! an input port left unused, or an output of a block wired to a net no pin
//! takes. Such a net has no track, as it goes nowhere; the layout must not
//! look one up for it when it checks whether a wire can go straight.

use creda_schem::file::read_project;
use creda_schem::geometry::disagreements;

const TOML: &str = "name = \"t\"\ntop = \"t\"\nformat = 4\n";

#[test]
fn a_net_nothing_reads_is_laid_out() {
    // p_b feeds all four inputs of the gate. The unused ports below it sit
    // where the inputs after the first come in, in the column before them.
    let module = r#"Module(
  name: "t",
  params: [],
  ports: [
    Port(id: "p_b", name: "b", dir: In, width: 1),
    Port(id: "p_u1", name: "u1", dir: In, width: 1),
    Port(id: "p_u2", name: "u2", dir: In, width: 1),
    Port(id: "p_u3", name: "u3", dir: In, width: 1),
    Port(id: "p_u4", name: "u4", dir: In, width: 1),
    Port(id: "p_u5", name: "u5", dir: In, width: 1),
    Port(id: "p_u6", name: "u6", dir: In, width: 1),
    Port(id: "p_y", name: "y", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_g", name: "g", of: "and", params: {"INPUTS": 4}, conn: {"A": "p_b", "B": "p_b", "C": "p_b", "D": "p_b", "Y": "p_y"}),
    Inst(id: "u_k", name: "k", of: "const", params: {"VALUE": 1}, conn: {"Y": "n_spare"}),
  ],
  nets: [
    Net(id: "n_spare", name: "spare", width: 1),
  ],
  geometry: Geometry(places: [], wires: []),
)
"#;
    let project = read_project(TOML, &[("t.ron".into(), module.into())]).unwrap();
    let mut module = project.modules["t"].clone();
    creda_schem::layout::lay_out(&mut module, &project).unwrap();
    assert_eq!(disagreements(&module, &project), Vec::<String>::new());
    // Every port and instance has a place; the wires reach the gate.
    assert_eq!(
        module.geometry.places.len(),
        module.ports.len() + module.instances.len()
    );
    assert!(!module.geometry.wires.is_empty());
}
