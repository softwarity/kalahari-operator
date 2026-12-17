//! The Kalahari operator.

mod crd;

fn main() -> anyhow::Result<()> {
    for c in crd::all() {
        println!("---");
        print!("{}", serde_norway::to_string(&c)?);
    }
    Ok(())
}
