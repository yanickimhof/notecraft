//! Prints the text the system reads in a picture or a PDF: `ocr_text FILE`.

fn main() {
    let path = std::env::args().nth(1).expect("a picture file");
    for line in notecraft_meeting::ocr::read_document(std::path::Path::new(&path)) {
        println!("{line}");
    }
}
