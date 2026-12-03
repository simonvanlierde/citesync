#[path = "../tests/support/author_order.rs"]
mod author_order;

fn main() -> Result<(), String> {
    author_order::check_author_order(citesync_cff_experiment::arrange_authors)
}
