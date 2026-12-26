use lk_lang::{key, tr};

#[test]
fn textos_y_respaldo() {
    lk_lang::place::pretend("CO", "America/Bogota", -18000);
    assert_eq!((tr!("Guardar"), lk_lang::server(), lk_lang::browser()), ("Guardar", "es", "es-419"));
    assert_eq!(tr!("%n comentario(s)", n = 1), "1 comentario");
    assert_eq!(tr!("Eliminar a %1 del grupo", "Ana"), "Eliminar a Ana del grupo");
    assert_eq!(lk_lang::accept_language(), "es-419,es;q=0.9");

    assert!(lk_lang::set("de") && !lk_lang::set("de") && !lk_lang::set("xx"));
    assert_eq!((lk_lang::name(), lk_lang::rtl(), lk_lang::chosen().as_str()), ("Deutsch", false, "de"));
    assert_eq!(lk_lang::text(key!("Guardar")), "Speichern");
    assert_eq!(lk_lang::accept_language(), "de-DE,de;q=0.9,en-US;q=0.8,en;q=0.7");
    lk_lang::set("ja");
    assert_eq!(lk_lang::accept_language(), "ja,en-US;q=0.9,en;q=0.8");
    assert_eq!(lk_lang::text("esto no existe⟦nota⟧"), "esto no existe");

    lk_lang::set("ar");
    assert!(lk_lang::rtl());
    lk_lang::set("ru");
    let one = tr!("%n comentario(s)", n = 21);
    assert!(one.starts_with("21 ") && one != tr!("%n comentario(s)", n = 22).replace("22", "21"));

    for info in lk_lang::ALL {
        lk_lang::set(info.code);
        assert_eq!(lk_lang::code(), info.code);
        if info.code != "es" {
            assert!(!tr!("Notificaciones").is_empty());
        }
    }
    lk_lang::start("auto");
    assert!(!lk_lang::system_name().is_empty() && lk_lang::chosen() == "auto");
}
