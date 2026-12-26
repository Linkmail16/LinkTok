const JOINTS: &[(&str, &str, &str, &str)] = &[
    ("id", " dan ", ", ", ", dan "),
    ("ms", " dan ", ", ", " dan "),
    ("ca", " i ", ", ", " i "),
    ("cs", " a ", ", ", " a "),
    ("da", " og ", ", ", " og "),
    ("de", " und ", ", ", " und "),
    ("en", " and ", ", ", ", and "),
    ("es", " y ", ", ", " y "),
    ("fil", " at ", ", ", ", at "),
    ("fr", " et ", ", ", " et "),
    ("it", " e ", ", ", " e "),
    ("hu", " és ", ", ", " és "),
    ("nl", " en ", ", ", " en "),
    ("nb", " og ", ", ", " og "),
    ("pl", " i ", ", ", " i "),
    ("pt-BR", " e ", ", ", " e "),
    ("pt-PT", " e ", ", ", " e "),
    ("ro", " și ", ", ", " și "),
    ("fi", " ja ", ", ", " ja "),
    ("sv", " och ", ", ", " och "),
    ("vi", " và ", ", ", " và "),
    ("tr", " ve ", ", ", " ve "),
    ("el", " και ", ", ", " και "),
    ("bg", " и ", ", ", " и "),
    ("ru", " и ", ", ", " и "),
    ("uk", " і ", ", ", " і "),
    ("he", " ו", ", ", " ו"),
    ("ar", " و", " و", " و"),
    ("fa", " و ", "،‏ ", "، و "),
    ("ur", " اور ", "، ", "، اور "),
    ("hi", " और ", ", ", ", और "),
    ("bn", " এবং ", ", ", " এবং "),
    ("th", "และ", " ", " และ"),
    ("ko", " 및 ", ", ", " 및 "),
    ("ja", "、", "、", "、"),
    ("zh-Hans", "和", "、", "和"),
    ("zh-Hant", "和", "、", "和"),
];

pub fn list(names: &[String]) -> String {
    let code = crate::code();
    let (_, two, middle, last) = JOINTS.iter().find(|j| j.0 == code).unwrap_or(&("", " y ", ", ", " y "));
    match names {
        [] => String::new(),
        [a, b] => format!("{a}{two}{b}"),
        [one] => one.clone(),
        [first @ .., end] => format!("{}{last}{end}", first.join(middle)),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn personas_en_cada_idioma() {
        let who = ["Ana", "Luis", "Eva"].map(String::from);
        let say = |code| {
            crate::only_here(Some(code));
            [super::list(&who[..1]), super::list(&who[..2]), super::list(&who)]
        };
        assert_eq!(say("es"), ["Ana", "Ana y Luis", "Ana, Luis y Eva"]);
        assert_eq!(say("en"), ["Ana", "Ana and Luis", "Ana, Luis, and Eva"]);
        assert_eq!(say("ja")[2], "Ana、Luis、Eva");
        assert!(crate::ALL.iter().all(|i| super::JOINTS.iter().any(|j| j.0 == i.code)));
    }
}
