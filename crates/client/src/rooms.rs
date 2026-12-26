//! Room browser labels and availability.
use game::rooms::{Listing, Stage, Summary};

pub use lightrooms::rooms::room_from_hash;

pub fn next_room(listing: &Listing) -> Option<String> {
    if listing.full {
        return None;
    }
    (1..=listing.rooms.len() + 1)
        .map(|n| format!("room-{n}"))
        .find(|name| !listing.rooms.iter().any(|r| &r.name == name))
}

/// What the home page offers: a new room, while the server has one to spare,
/// and the rooms a player can join now.
pub fn choices(listing: &Listing) -> (Option<String>, Vec<&str>) {
    let open = listing
        .rooms
        .iter()
        .filter(|r| unavailable(&r.summary).is_none())
        .map(|r| r.name.as_str())
        .collect();
    (next_room(listing), open)
}

pub fn title(room: &str) -> String {
    match room
        .strip_prefix("room-")
        .and_then(|n| n.parse::<usize>().ok())
    {
        Some(n) => format!("Room {n}"),
        None => format!("Room #{room}"),
    }
}

pub fn unavailable(s: &Summary) -> Option<&'static str> {
    if s.stage == Stage::Playing {
        Some("Playing")
    } else if s.players >= s.capacity {
        Some("Full")
    } else {
        None
    }
}

/// The home page's line after a room turned the player away. It names no
/// next step, as the buttons under it are only the ones that work now.
pub fn refused(creating: bool) -> &'static str {
    if creating {
        "Someone else just took that room. Please try again."
    } else {
        "That room is full or already playing."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reuse_the_first_gap_and_respect_the_server_cap() {
        let mut l: Listing = serde_json::from_str(
            r#"{"max":20,"full":false,"rooms":[
            {"name":"room-3","players":2,"capacity":3,"host":"Ann","stage":"Playing"},
            {"name":"room-1","players":1,"capacity":1,"host":null,"stage":"Lobby"}]}"#,
        )
        .unwrap();
        assert_eq!(next_room(&l).as_deref(), Some("room-2"));
        assert_eq!(title("room-2"), "Room 2");
        assert_eq!(unavailable(&l.rooms[0].summary), Some("Playing"));
        assert_eq!(unavailable(&l.rooms[1].summary), Some("Full"));
        l.rooms[1].summary.capacity = 2;
        assert_eq!(unavailable(&l.rooms[1].summary), None);
        l.full = true;
        assert_eq!(next_room(&l), None);
        assert_eq!(next_room(&Listing::new([])).as_deref(), Some("room-1"));
        assert_eq!(choices(&l), (None, vec!["room-1"]));
        l.full = false;
        assert_eq!(choices(&l), (Some("room-2".into()), vec!["room-1"]));
        assert_eq!(choices(&Listing::new([])), (Some("room-1".into()), vec![]));
    }
}
