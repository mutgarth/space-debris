use tinydecide::{Question, TinyDecide};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (prompt, options, cases): (String, Vec<String>, Vec<(String, String, String, bool)>) =
        serde_json::from_reader(std::fs::File::open("bench.json")?)?;
    let now = std::time::Instant::now();
    let model = TinyDecide::load(std::env::args().nth(1).unwrap())?;
    eprintln!("load {:?}", now.elapsed());
    for (style, name, state, y) in cases {
        for i in 0..2 {
            let opts = [options[i].as_str(), options[1 - i].as_str()];
            let r = model.answer(&state, &[Question::choice(&prompt, &opts)])?;
            let p = r.answers[0].probs[i];
            println!("{}\t{}\t{}\t{}\t{}\t{}", style, name, y as u8, i, p, r.ms);
        }
    }
    Ok(())
}
