// Focused relation classification with the same Laya English int4 model.
// Binding means that the statement requires equal default request timeouts.
use engram_core::laya::{LayaModel, Question, StateValue, state_json};
fn main(){
    let root = std::env::var_os("ENGRAM_CACHE").map(std::path::PathBuf::from)
        .unwrap_or_else(||std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join(".cache/engram"));
    let model = LayaModel::from_dir(&root.join("laya-en-int4")).unwrap();
    let mut options = [
        ("yes","the two default request timeout values must match"),
        ("no","the text does not require the two default request timeout values to match")
    ];
    let instruction="Does the statement require the API and worker to have identical default request timeouts?";
    let first=Question::choice(instruction,&options);
    options.reverse();
    let second=Question::choice(instruction,&options);
    let cases = [
        (true, "The worker and API always use the same default request timeout."),
        (false,"The worker and API use the same timeout library."),
        (true, "The worker's default request timeout must equal the API's."),
        (false,"The worker's default request timeout may equal the API's."),
        (true, "The worker inherits the API's default request timeout without overrides."),
        (false,"The worker inherits the API's default request timeout unless explicitly overridden."),
        (true, "The API and worker may never differ in their default request timeout."),
        (false,"The API and worker may differ in their default request timeout."),
        (true, "Both the worker and API must use 30 seconds as their default request timeout."),
        (false,"Both the worker and API must support a request timeout of 30 seconds."),
        (true, "Whatever the default request timeout is on the API, copy it exactly to the worker."),
        (false,"Whatever the default request timeout is on the API, the worker sets its own."),
        (true, "A single default request timeout applies to both the API and worker."),
        (false,"A single maximum request timeout applies to both the API and worker."),
        (true, "The API and worker are required to use identical default request timeouts."),
        (false,"The API and worker are not required to use identical default request timeouts.")
    ];
    println!("case\tbinding\tyes_first_score\tyes_last_score\tstatement");
    for (i,(binding,text)) in cases.iter().enumerate() {
        let s=state_json(&[("statement",StateValue::Text(text.to_string()))]);
        let p=model.decide(&[(s.clone(),&first),(s,&second)]).unwrap();
        println!("{}\t{}\t{:.6}\t{:.6}\t{}",i+1,binding,p[0][0],p[1][1],text);
    }
}
