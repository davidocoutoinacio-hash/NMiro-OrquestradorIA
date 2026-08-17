//! Árvore de arquivos + leitura/escrita pra IDE embutida (10.x). Pasta
//! aberta é escolhida pelo usuário (picker nativo já existente,
//! `select_workspace_directory`) — não amarrada a nenhum agente. Listagem é
//! rasa (um nível por chamada, expandido sob demanda pela árvore no
//! frontend), nunca uma varredura recursiva da pasta inteira de uma vez.

use std::path::{Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

pub fn list_directory(path: &Path) -> Result<Vec<DirEntry>, String> {
    let mut entries: Vec<DirEntry> = std::fs::read_dir(path)
        .map_err(|error| format!("falha ao ler {}: {error}", path.display()))?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name() != ".git")
        .map(|entry| {
            let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            DirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.path().to_string_lossy().into_owned(),
                is_dir,
            }
        })
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(entries)
}

/// Só aceita um caminho cujo canônico esteja dentro do canônico de `root` —
/// impede ler/escrever fora da pasta aberta na IDE mesmo que o frontend
/// (bug ou, em tese, um pedido malicioso) mande um `..`/link simbólico pra
/// fora. Exige que `path` já exista (cobre leitura e edição de arquivo
/// existente; criar arquivo novo fica fora desta primeira versão).
fn ensure_within_root(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let canonical_root = root
        .canonicalize()
        .map_err(|error| format!("pasta raiz inválida: {error}"))?;
    let canonical_path = path
        .canonicalize()
        .map_err(|error| format!("caminho inválido: {error}"))?;
    if !canonical_path.starts_with(&canonical_root) {
        return Err("caminho fora da pasta aberta na IDE".to_owned());
    }
    Ok(canonical_path)
}

pub fn read_text_file(root: &Path, path: &Path) -> Result<String, String> {
    let target = ensure_within_root(root, path)?;
    std::fs::read_to_string(&target).map_err(|error| format!("falha ao ler {}: {error}", target.display()))
}

pub fn write_text_file(root: &Path, path: &Path, content: &str) -> Result<(), String> {
    let target = ensure_within_root(root, path)?;
    std::fs::write(&target, content).map_err(|error| format!("falha ao escrever {}: {error}", target.display()))
}

/// Pra preview de imagem (10.x): base64 em vez do protocolo `asset:` do
/// Tauri — esse exigiria uma capability nova de escopo amplo (a IDE abre
/// pastas escolhidas pelo usuário, não conhecidas de antemão, então não dá
/// pra restringir o escopo do `asset:` a algo específico sem liberar
/// basicamente qualquer caminho). Reaproveita a mesma leitura com guarda de
/// travessia de `read_text_file`, só que em bytes — `data:` URI já é
/// permitido no `img-src` da CSP, sem tocar em permissão nenhuma.
pub fn read_binary_file_base64(root: &Path, path: &Path) -> Result<String, String> {
    let target = ensure_within_root(root, path)?;
    let bytes = std::fs::read(&target).map_err(|error| format!("falha ao ler {}: {error}", target.display()))?;
    Ok(BASE64.encode(bytes))
}

/// Variante de `ensure_within_root` pra um caminho que ainda NÃO existe
/// (criar arquivo/pasta, ou o destino de mover/copiar) — não dá pra
/// canonicalizar algo que não existe, então valida o PAI (que precisa
/// existir e estar dentro da raiz) e usa só o nome final do caminho pedido,
/// descartando qualquer componente de diretório embutido nele — blinda
/// contra um nome tipo `"a/../../b"` disfarçado de nome de arquivo só.
fn ensure_new_path_within_root(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let name = path.file_name().ok_or_else(|| "nome de arquivo ou pasta inválido".to_owned())?;
    let parent = path.parent().filter(|candidate| !candidate.as_os_str().is_empty()).unwrap_or(root);
    let canonical_parent = ensure_within_root(root, parent)?;
    let target = canonical_parent.join(name);
    if target.exists() {
        return Err("já existe um arquivo ou pasta com esse nome".to_owned());
    }
    Ok(target)
}

pub fn create_file(root: &Path, path: &Path) -> Result<(), String> {
    let target = ensure_new_path_within_root(root, path)?;
    std::fs::write(&target, "").map_err(|error| format!("falha ao criar {}: {error}", target.display()))
}

pub fn create_directory(root: &Path, path: &Path) -> Result<(), String> {
    let target = ensure_new_path_within_root(root, path)?;
    std::fs::create_dir(&target).map_err(|error| format!("falha ao criar pasta {}: {error}", target.display()))
}

/// Renomear e mover (recortar + colar) são a mesma operação de filesystem —
/// o frontend só muda o `to` que envia.
pub fn rename_entry(root: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let source = ensure_within_root(root, from)?;
    let target = ensure_new_path_within_root(root, to)?;
    std::fs::rename(&source, &target).map_err(|error| format!("falha ao mover {}: {error}", source.display()))
}

pub fn delete_entry(root: &Path, path: &Path) -> Result<(), String> {
    let target = ensure_within_root(root, path)?;
    let canonical_root = root.canonicalize().map_err(|error| format!("pasta raiz inválida: {error}"))?;
    if target == canonical_root {
        return Err("não é possível excluir a pasta raiz aberta na IDE".to_owned());
    }
    let metadata = std::fs::symlink_metadata(&target).map_err(|error| format!("falha ao ler {}: {error}", target.display()))?;
    let result = if metadata.is_dir() { std::fs::remove_dir_all(&target) } else { std::fs::remove_file(&target) };
    result.map_err(|error| format!("falha ao excluir {}: {error}", target.display()))
}

pub fn copy_entry(root: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let source = ensure_within_root(root, from)?;
    let target = ensure_new_path_within_root(root, to)?;
    let metadata = std::fs::symlink_metadata(&source).map_err(|error| format!("falha ao ler {}: {error}", source.display()))?;
    if metadata.is_dir() { copy_dir_recursive(&source, &target) } else { copy_file(&source, &target) }
}

fn copy_file(source: &Path, target: &Path) -> Result<(), String> {
    std::fs::copy(source, target)
        .map(|_| ())
        .map_err(|error| format!("falha ao copiar {}: {error}", source.display()))
}

fn copy_dir_recursive(source: &Path, target: &Path) -> Result<(), String> {
    std::fs::create_dir(target).map_err(|error| format!("falha ao criar {}: {error}", target.display()))?;
    for entry in std::fs::read_dir(source).map_err(|error| format!("falha ao ler {}: {error}", source.display()))? {
        let entry = entry.map_err(|error| format!("falha ao ler entrada de {}: {error}", source.display()))?;
        let entry_target = target.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|error| format!("falha ao ler tipo de {}: {error}", entry.path().display()))?;
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &entry_target)?;
        } else {
            copy_file(&entry.path(), &entry_target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_directories_before_files_alphabetically() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.txt"), "").unwrap();
        std::fs::create_dir(dir.path().join("a-folder")).unwrap();
        std::fs::write(dir.path().join("a.txt"), "").unwrap();
        let entries = list_directory(dir.path()).unwrap();
        assert_eq!(entries[0].name, "a-folder");
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].name, "a.txt");
        assert_eq!(entries[2].name, "b.txt");
    }

    #[test]
    fn hides_the_git_directory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        let entries = list_directory(dir.path()).unwrap();
        assert!(entries.is_empty());
    }

    #[test]
    fn reads_and_writes_a_file_inside_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "hello").unwrap();
        assert_eq!(read_text_file(dir.path(), &file).unwrap(), "hello");
        write_text_file(dir.path(), &file, "changed").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "changed");
    }

    #[test]
    fn reads_binary_content_as_base64() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pixel.png");
        std::fs::write(&file, [0x89, b'P', b'N', b'G', 0x00, 0xFF]).unwrap();
        let encoded = read_binary_file_base64(dir.path(), &file).unwrap();
        assert_eq!(BASE64.decode(encoded).unwrap(), vec![0x89, b'P', b'N', b'G', 0x00, 0xFF]);
    }

    #[test]
    fn rejects_binary_read_outside_the_root() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.png");
        std::fs::write(&secret, [1, 2, 3]).unwrap();
        assert!(read_binary_file_base64(root.path(), &secret).is_err());
    }

    #[test]
    fn rejects_a_path_outside_the_root_even_with_traversal() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, "top secret").unwrap();
        let traversal = root
            .path()
            .join("..")
            .join(outside.path().file_name().unwrap())
            .join("secret.txt");
        let result = read_text_file(root.path(), &traversal);
        assert!(result.is_err());
        let write_result = write_text_file(root.path(), &secret, "overwritten");
        assert!(write_result.is_err());
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "top secret");
    }

    #[test]
    fn creates_a_new_file_and_a_new_directory() {
        let dir = tempfile::tempdir().unwrap();
        create_file(dir.path(), &dir.path().join("novo.txt")).unwrap();
        assert!(dir.path().join("novo.txt").is_file());
        create_directory(dir.path(), &dir.path().join("nova-pasta")).unwrap();
        assert!(dir.path().join("nova-pasta").is_dir());
    }

    #[test]
    fn rejects_creating_a_file_that_already_exists() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("a.txt");
        std::fs::write(&target, "").unwrap();
        assert!(create_file(dir.path(), &target).is_err());
    }

    #[test]
    fn rejects_creating_outside_the_root_via_traversal() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let traversal = root.path().join("..").join(outside.path().file_name().unwrap()).join("evil.txt");
        assert!(create_file(root.path(), &traversal).is_err());
        assert!(!outside.path().join("evil.txt").exists());
    }

    #[test]
    fn renames_a_file_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("old.txt");
        std::fs::write(&from, "conteudo").unwrap();
        let to = dir.path().join("new.txt");
        rename_entry(dir.path(), &from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "conteudo");
    }

    #[test]
    fn moves_a_directory_into_another_via_rename() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("src-folder");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("inner.txt"), "x").unwrap();
        let dest_parent = dir.path().join("dest");
        std::fs::create_dir(&dest_parent).unwrap();
        let dest = dest_parent.join("src-folder");
        rename_entry(dir.path(), &source, &dest).unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read_to_string(dest.join("inner.txt")).unwrap(), "x");
    }

    #[test]
    fn deletes_a_file_and_a_directory_recursively() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        delete_entry(dir.path(), &file).unwrap();
        assert!(!file.exists());

        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("nested.txt"), "y").unwrap();
        delete_entry(dir.path(), &folder).unwrap();
        assert!(!folder.exists());
    }

    #[test]
    fn refuses_to_delete_the_open_root() {
        let dir = tempfile::tempdir().unwrap();
        assert!(delete_entry(dir.path(), dir.path()).is_err());
        assert!(dir.path().exists());
    }

    #[test]
    fn copies_a_file_leaving_the_original_intact() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.txt");
        std::fs::write(&source, "conteudo").unwrap();
        let target = dir.path().join("b.txt");
        copy_entry(dir.path(), &source, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "conteudo");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "conteudo");
    }

    #[test]
    fn copies_a_directory_recursively() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("src-folder");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(source.join("nested")).unwrap();
        std::fs::write(source.join("nested").join("deep.txt"), "z").unwrap();
        let target = dir.path().join("copy-folder");
        copy_entry(dir.path(), &source, &target).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("nested").join("deep.txt")).unwrap(), "z");
        // original intacto
        assert!(source.join("nested").join("deep.txt").exists());
    }

    #[test]
    fn rejects_copy_or_rename_into_an_existing_target() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.txt");
        std::fs::write(&source, "1").unwrap();
        let target = dir.path().join("b.txt");
        std::fs::write(&target, "2").unwrap();
        assert!(copy_entry(dir.path(), &source, &target).is_err());
        assert!(rename_entry(dir.path(), &source, &target).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "2");
    }
}
