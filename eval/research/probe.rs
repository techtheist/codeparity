// Standalone probe linked to a fastembed-enabled engram_core. Writes TSV to stdout.
// Illustrative English cases. Scope dimensions are independent. A default is single-valued
// per service, property, environment and release. A library allows distinct configurations.
fn main() {
    let a = "In production v2, the API's default request timeout is 30 seconds.";
    let b = "In production v2, the worker's default request timeout is 60 seconds.";
    let pairs = [
        ("exact","conflict",a,"In production v2, the API's default request timeout is 60 seconds."),
        ("unit","compatible",a,"In production v2, the API's default request timeout is 30000 milliseconds."),
        ("unit_flip","conflict",a,"In production v2, the API's default request timeout is 60000 milliseconds."),
        ("env","compatible",a,"In staging v2, the API's default request timeout is 60 seconds."),
        ("version","compatible",a,"In production v1, the API's default request timeout is 60 seconds."),
        ("property","compatible",a,"In production v2, the API's maximum request timeout is 60 seconds."),
        ("service","compatible",a,b),
        ("proposal","compatible",a,"We propose changing the API's default request timeout to 60 seconds in production v2."),
        ("missing_scope","unknown",a,"The API's default request timeout is 60 seconds."),
        ("shared_code","compatible","The worker and API use the same timeout library. In production v2, the API's default request timeout is 30 seconds.",b),
        ("shared_value","conflict","The worker and API always use the same default request timeout. In production v2, the API's default request timeout is 30 seconds.",b),
        ("range","conflict","In production v2, the API's default request timeout is less than 30 seconds.",a),
        ("inclusive","compatible","In production v2, the API's default request timeout is at most 30 seconds.",a),
        ("converted","compatible","The client retries after exactly 1 minute.","The client retries after exactly 60 seconds."),
        ("negation","conflict","The importer never retries failed jobs.","The importer sometimes retries failed jobs.")
    ];
    let root = std::env::var_os("ENGRAM_CACHE").map(std::path::PathBuf::from)
        .unwrap_or_else(||std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join(".cache/engram"));
    println!("model\tcase\texpected\tforward\tbackward\tmax\tpremise\thypothesis");
    for name in ["deberta-v3-small-tasksource-nli","laya-en-int4"] {
        let model = engram_core::nli::load_dir(&root.join(name)).unwrap();
        for (case,expected,x,y) in pairs {
            let j = model.judge_pair(x,y).unwrap();
            println!("{name}\t{case}\t{expected}\t{:.6}\t{:.6}\t{:.6}\t{x}\t{y}",j.forward.contradiction,j.backward.contradiction,j.contradiction());
        }
    }
}
