use super::*;

/// Model side: every name of the one list is too broad directly in the home
/// folder, in any case, also inside a OneDrive folder there, and nowhere else.
#[test]
fn every_broad_folder_name_of_every_language_is_too_broad_in_the_home_folder() {
    let home = Path::new("/home/x");
    assert_eq!(BROAD_FOLDER_NAMES.len(), 17);
    for (name, label) in BROAD_FOLDER_NAMES {
        assert!(is_too_broad_folder_with(Some(home), &home.join(name)), "{name} in the home folder");
        let capitalised: String = name.chars().next().into_iter().flat_map(char::to_uppercase).chain(name.chars().skip(1)).collect();
        assert!(is_too_broad_folder_with(Some(home), &home.join(&capitalised)), "{capitalised} in the home folder");
        assert!(is_too_broad_folder_with(Some(home), &home.join("OneDrive").join(name)), "{name} in OneDrive");
        assert!(!is_too_broad_folder_with(Some(home), &home.join("projects").join(name)), "{name} deeper down is a folder like any other");
        assert_eq!(broad_folder_label(name), Some(label));
        assert_eq!(broad_folder_label(&capitalised), Some(label), "the word is found in any case");
    }
    // The German, French, Spanish and Italian names the old list did not know.
    for name in ["Dokumente", "Schreibtisch", "T\u{e9}l\u{e9}chargements", "Telechargements", "Descargas", "Documentos", "Escritorio", "Scrivania", "Documenti", "Scaricati"] {
        assert!(is_too_broad_folder_with(Some(home), &home.join(name)), "{name}");
    }
}

#[test]
fn a_subject_folder_and_a_missing_home_are_not_too_broad_by_name() {
    let home = Path::new("/home/x");
    assert!(!is_too_broad_folder_with(Some(home), &home.join("Kitchen renovation")));
    assert!(!is_too_broad_folder_with(Some(home), &home.join("Documents and more")));
    assert!(is_too_broad_folder_with(Some(home), home), "the home folder itself");
    assert!(is_too_broad_folder_with(None, Path::new("C:\\")), "a drive root, whoever the home folder is");
    assert!(!is_too_broad_folder_with(None, &home.join("Dokumente")), "without a home folder only roots are broad");
    assert_eq!(broad_folder_label("Kitchen"), None);
}
