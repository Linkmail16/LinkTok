use lk_update::Error;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq)]
pub enum Lang {
    Es,
    En,
    Pt,
    Fr,
}

pub fn lang() -> Lang {
    static LANG: OnceLock<Lang> = OnceLock::new();
    *LANG.get_or_init(|| {
        let code = lk_update::test_var("IDIOMA").unwrap_or_else(|| {
            match unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff {
                0x0a | 0x03 | 0x56 | 0x2d => "es",
                0x16 => "pt",
                0x0c => "fr",
                _ => "en",
            }
            .into()
        });
        match code.as_str() {
            "es" => Lang::Es,
            "pt" => Lang::Pt,
            "fr" => Lang::Fr,
            _ => Lang::En,
        }
    })
}

macro_rules! table {
    ($($(#[$m:meta])* $name:ident: $es:literal, $en:literal, $pt:literal, $fr:literal;)*) => {
        #[derive(Clone, Copy, Debug)]
        #[cfg_attr(test, derive(PartialEq))]
        pub enum T { $($(#[$m])* $name),* }
        impl T {
            pub fn all(self) -> [&'static str; 4] {
                match self { $(T::$name => [$es, $en, $pt, $fr]),* }
            }
        }

        #[cfg(test)]
        const ALL: &[T] = &[$(T::$name),*];
    };
}
table! {
    Tagline: "TikTok en tu PC", "TikTok on your PC", "TikTok no seu PC", "TikTok sur votre PC";
    Install: "Instalar", "Install", "Instalar", "Installer";
    Update: "Actualizar", "Update", "Atualizar", "Mettre à jour";
    Reinstall: "Reinstalar", "Reinstall", "Reinstalar", "Réinstaller";
    Uninstall: "Desinstalar", "Uninstall", "Desinstalar", "Désinstaller";
    Cancel: "Cancelar", "Cancel", "Cancelar", "Annuler";
    Close: "Cerrar", "Close", "Fechar", "Fermer";
    Retry: "Reintentar", "Try again", "Tentar de novo", "Réessayer";
    Open: "Abrir LinkTok", "Open LinkTok", "Abrir o LinkTok", "Ouvrir LinkTok";
    CloseIt: "Cerrar y seguir", "Close and continue", "Fechar e continuar", "Fermer et continuer";
    DesktopIcon: "Crear un acceso directo en el escritorio", "Create a desktop shortcut", "Criar um atalho na área de trabalho", "Créer un raccourci sur le bureau";
    WipeData: "Borrar también mis datos: cuenta, mensajes guardados y ajustes", "Also delete my data: account, saved messages and settings",
        "Apagar também meus dados: conta, mensagens salvas e ajustes", "Supprimer aussi mes données : compte, messages et réglages";
    OnlyYou: "Solo para tu usuario. No pide permisos de administrador.", "Just for your user. No administrator rights needed.",
        "Só para o seu usuário. Não pede permissão de administrador.", "Pour votre compte seulement. Sans droits d'administrateur.";
    ForThisPc: "Versión %1 · %2 · %3", "Version %1 · %2 · %3", "Versão %1 · %2 · %3", "Version %1 · %2 · %3";
    Bits64: "64 bits", "64-bit", "64 bits", "64 bits";
    Bits64V3: "64 bits con AVX2", "64-bit with AVX2", "64 bits com AVX2", "64 bits avec AVX2";
    Bits32: "32 bits", "32-bit", "32 bits", "32 bits";
    Arm: "ARM de 64 bits", "64-bit ARM", "ARM de 64 bits", "ARM 64 bits";
    Already: "Ya tienes la versión %1", "You already have version %1", "Você já tem a versão %1", "Vous avez déjà la version %1";
    Looking: "Buscando la última versión…", "Looking for the latest version…", "Procurando a última versão…", "Recherche de la dernière version…";
    Downloading: "Descargando LinkTok %1…", "Downloading LinkTok %1…", "Baixando o LinkTok %1…", "Téléchargement de LinkTok %1…";
    Reconnecting: "Se cortó la conexión. Reintentando…", "The connection dropped. Trying again…", "A conexão caiu. Tentando de novo…", "Connexion interrompue. Nouvel essai…";
    Placing: "Instalando…", "Installing…", "Instalando…", "Installation…";
    AlsoWebView: "También se instala WebView2, un componente gratuito de Microsoft que hace falta para resolver los captchas de TikTok.",
        "WebView2 will be installed too: a free Microsoft component needed to solve TikTok captchas.",
        "O WebView2 também será instalado: um componente gratuito da Microsoft, necessário para resolver os captchas do TikTok.",
        "WebView2 sera aussi installé : un composant gratuit de Microsoft, nécessaire pour résoudre les captchas de TikTok.";
    WebView: "Instalando WebView2…", "Installing WebView2…", "Instalando o WebView2…", "Installation de WebView2…";
    WebViewDetail: "Hace falta para resolver los captchas de TikTok.", "It's needed to solve TikTok captchas.",
        "É necessário para resolver os captchas do TikTok.", "Il est nécessaire pour résoudre les captchas de TikTok.";
    NoWebView: "WebView2 no se pudo instalar. LinkTok te lo ofrecerá cuando TikTok pida resolver un captcha.",
        "WebView2 couldn't be installed. LinkTok will offer it when TikTok asks you to solve a captcha.",
        "Não foi possível instalar o WebView2. O LinkTok vai oferecê-lo quando o TikTok pedir para resolver um captcha.",
        "WebView2 n'a pas pu être installé. LinkTok vous le proposera quand TikTok demandera de résoudre un captcha.";
    Removing: "Desinstalando…", "Uninstalling…", "Desinstalando…", "Désinstallation…";
    Cancelling: "Cancelando…", "Cancelling…", "Cancelando…", "Annulation…";
    Progress: "%1 de %2 MB · %3 MB/s", "%1 of %2 MB · %3 MB/s", "%1 de %2 MB · %3 MB/s", "%1 sur %2 Mo · %3 Mo/s";
    Done: "LinkTok está listo", "LinkTok is ready", "O LinkTok está pronto", "LinkTok est prêt";
    DoneDetail: "Lo tienes en el menú Inicio y se actualiza solo.", "It's in your Start menu and updates itself.",
        "Está no menu Iniciar e se atualiza sozinho.", "Il est dans le menu Démarrer et se met à jour tout seul.";
    Running: "LinkTok está abierto", "LinkTok is open", "O LinkTok está aberto", "LinkTok est ouvert";
    RunningDetail: "Hay que cerrarlo para seguir.", "It has to be closed to continue.", "É preciso fechá-lo para continuar.", "Il faut le fermer pour continuer.";
    AskUninstall: "¿Desinstalar LinkTok?", "Uninstall LinkTok?", "Desinstalar o LinkTok?", "Désinstaller LinkTok ?";
    KeepData: "Si no los borras, tu cuenta y tus mensajes seguirán aquí si vuelves a instalarlo.",
        "If you keep it, your account and messages will still be here if you install it again.",
        "Se não apagar, sua conta e suas mensagens continuarão aqui se você instalar de novo.",
        "Sinon, votre compte et vos messages seront toujours là si vous le réinstallez.";
    Gone: "LinkTok se desinstaló", "LinkTok was uninstalled", "O LinkTok foi desinstalado", "LinkTok a été désinstallé";
    GoneDetail: "Gracias por probarlo.", "Thanks for trying it.", "Obrigado por experimentar.", "Merci de l'avoir essayé.";
    Failed: "No se pudo instalar", "It couldn't be installed", "Não foi possível instalar", "L'installation a échoué";
    FailedUninstall: "No se pudo desinstalar", "It couldn't be uninstalled", "Não foi possível desinstalar", "La désinstallation a échoué";
    Offline: "No hay conexión a internet. Revísala y vuelve a intentarlo: seguirá donde se quedó.",
        "There's no internet connection. Check it and try again: it will pick up where it left off.",
        "Sem conexão com a internet. Verifique e tente de novo: vai continuar de onde parou.",
        "Pas de connexion Internet. Vérifiez-la et réessayez : le téléchargement reprendra où il en était.";
    Server: "GitHub no responde bien ahora mismo (error %1). Prueba dentro de un rato.", "GitHub isn't responding properly right now (error %1). Try again in a while.",
        "O GitHub não está respondendo bem agora (erro %1). Tente daqui a pouco.", "GitHub ne répond pas correctement (erreur %1). Réessayez dans un moment.";
    NoRelease: "Todavía no hay ninguna versión publicada.", "No version has been published yet.", "Ainda não há nenhuma versão publicada.", "Aucune version n'a encore été publiée.";
    NoSpace: "No hay espacio en el disco. Libera %1 MB y vuelve a intentarlo.", "There isn't enough disk space. Free up %1 MB and try again.",
        "Não há espaço no disco. Libere %1 MB e tente de novo.", "Espace disque insuffisant. Libérez %1 Mo et réessayez.";
    Damaged: "Lo que llegó no es la versión que publicamos, así que no se instaló nada. Vuelve a intentarlo; si sigue igual, prueba con otra red.",
        "What arrived isn't the version we published, so nothing was installed. Try again; if it keeps happening, use another network.",
        "O que chegou não é a versão que publicamos, então nada foi instalado. Tente de novo; se continuar, use outra rede.",
        "Le fichier reçu n'est pas la version publiée, rien n'a été installé. Réessayez ; si cela continue, essayez un autre réseau.";
    TooOld: "Este Windows es demasiado viejo. LinkTok necesita Windows 10 (versión 1809) o más nuevo.", "This Windows is too old. LinkTok needs Windows 10 (version 1809) or newer.",
        "Este Windows é antigo demais. O LinkTok precisa do Windows 10 (versão 1809) ou mais novo.", "Ce Windows est trop ancien. LinkTok a besoin de Windows 10 (version 1809) ou plus récent.";
    NoPackage: "No hay una versión de LinkTok para el procesador de este equipo.", "There's no LinkTok version for this computer's processor.",
        "Não há uma versão do LinkTok para o processador deste computador.", "Il n'y a pas de version de LinkTok pour le processeur de cet ordinateur.";
    Disk: "No se pudo escribir en la carpeta de LinkTok. Cierra la app, o el antivirus si la está revisando, y vuelve a intentarlo.",
        "Couldn't write to the LinkTok folder. Close the app, or the antivirus if it's checking it, and try again.",
        "Não foi possível gravar na pasta do LinkTok. Feche o app, ou o antivírus se estiver verificando, e tente de novo.",
        "Impossible d'écrire dans le dossier de LinkTok. Fermez l'application, ou l'antivirus s'il l'analyse, et réessayez.";
}

pub fn tr(t: T) -> &'static str {
    t.all()[lang() as usize]
}

pub fn fill(t: T, with: &[&str]) -> String {
    with.iter().enumerate().fold(tr(t).to_string(), |s, (i, v)| s.replace(&format!("%{}", i + 1), v))
}

pub fn decimal(n: f64) -> String {
    let s = format!("{n:.1}");
    if lang() == Lang::En { s } else { s.replace('.', ",") }
}

pub fn error(e: &Error) -> String {
    match e {
        Error::Offline(_) => tr(T::Offline).into(),
        Error::Server(c) => fill(T::Server, &[&c.to_string()]),
        Error::NoRelease => tr(T::NoRelease).into(),
        Error::NoSpace(n) => fill(T::NoSpace, &[&n.div_ceil(1 << 20).max(100).to_string()]),
        Error::BadSignature | Error::Corrupt(_) | Error::OldRelease(_) => tr(T::Damaged).into(),
        Error::NoPackage => tr(T::NoPackage).into(),
        Error::TooOld(_) => tr(T::TooOld).into(),
        Error::Cancelled | Error::Disk(_) => tr(T::Disk).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_the_same_data() {
        for t in ALL {
            let marks = t.all().map(|s| (1..4).map(|i| s.matches(&format!("%{i}")).count()).collect::<Vec<_>>());
            assert!(marks.iter().all(|m| *m == marks[0]), "{t:?}");
            assert!(t.all().iter().all(|s| !s.is_empty() && s.chars().all(|c| (c as u32) < 0x100 || "…–—‘’“”".contains(c))), "{t:?}");
        }
    }
}
