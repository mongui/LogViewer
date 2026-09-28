use std::fs::File;
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use crate::parser::{decode_bytes, parse_line};
use crate::profile::CompiledProfile;

/// Una fila del grid: la línea original y dónde empieza y acaba cada celda
/// dentro de ella. Toda celda es un trozo de la línea (una captura, o la
/// línea entera si no casa), así el texto se guarda una sola vez y cada fila
/// cuesta dos reservas de memoria en vez de una por celda.
#[derive(Debug, Clone)]
pub struct Row {
    raw: Box<str>,
    /// Rango de bytes de `raw` de cada columna.
    spans: Box<[(u32, u32)]>,
    pub matched: bool,
}

impl Row {
    pub fn new(raw: String, spans: Vec<(u32, u32)>, matched: bool) -> Self {
        Self {
            raw: raw.into_boxed_str(),
            spans: spans.into_boxed_slice(),
            matched,
        }
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Texto de la celda `i` ("" si la fila no tiene esa columna).
    pub fn cell(&self, i: usize) -> &str {
        self.spans
            .get(i)
            .map_or("", |&(a, b)| &self.raw[a as usize..b as usize])
    }

    pub fn cells(&self) -> impl Iterator<Item = &str> {
        (0..self.spans.len()).map(|i| self.cell(i))
    }

    /// Devuelve la línea original (para re-parsearla sin copiarla).
    pub fn into_raw(self) -> String {
        self.raw.into_string()
    }
}

/// Bytes del principio del fichero que se guardan como huella para detectar
/// que fue reemplazado (rotado) aunque el nuevo ya sea más grande.
const HEAD_LEN: usize = 1024;

/// Resultado de comparar el fichero en disco con lo ya leído.
#[derive(Debug, PartialEq, Eq)]
pub enum Probe {
    /// Nada nuevo.
    Unchanged,
    /// Mismo fichero con bytes nuevos al final (cuántos): basta con leer el delta.
    Grew(u64),
    /// Truncado, rotado o reemplazado: hay que recargar entero.
    Replaced,
}

/// Lee los primeros `HEAD_LEN` bytes (o menos, si el fichero es más corto).
pub(crate) fn read_head(file: &mut File) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut head = Vec::with_capacity(HEAD_LEN);
    file.by_ref().take(HEAD_LEN as u64).read_to_end(&mut head)?;
    Ok(head)
}

/// Lee `reader` hasta el final en bloques de 1MB y parsea cada línea
/// terminada en `\n` (quitando los `\r` finales; las vacías intermedias
/// cuentan). `carry` entra con el fragmento pendiente de la lectura anterior
/// y sale con el nuevo: una línea partida entre dos lecturas se emite una
/// sola vez y completa, nunca parcial.
/// Las filas se entregan a `emit` en lotes de hasta `batch` junto con los
/// bytes leídos hasta ese momento; si `emit` devuelve false se deja de leer
/// (cancelado). Devuelve los bytes leídos.
pub(crate) fn read_lines(
    reader: &mut impl Read,
    carry: &mut Vec<u8>,
    compiled: &CompiledProfile,
    batch: usize,
    mut emit: impl FnMut(Vec<Row>, u64) -> bool,
) -> std::io::Result<u64> {
    let mut block = vec![0u8; 1024 * 1024];
    let mut rows = Vec::new();
    let mut read = 0u64;
    loop {
        let n = match reader.read(&mut block) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        read += n as u64;
        carry.extend_from_slice(&block[..n]);
        if let Some(pos) = carry.iter().rposition(|b| *b == b'\n') {
            let complete: Vec<u8> = carry.drain(..=pos).collect();
            // `complete` termina en \n: todo lo anterior son líneas reales
            // (incluidas las vacías intermedias).
            let body = &complete[..complete.len() - 1];
            for raw_line in body.split(|b| *b == b'\n') {
                let mut line = raw_line;
                while line.last().is_some_and(|b| *b == b'\r') {
                    line = &line[..line.len() - 1];
                }
                rows.push(parse_line(decode_bytes(line), compiled));
                if rows.len() >= batch && !emit(std::mem::take(&mut rows), read) {
                    return Ok(read);
                }
            }
        }
    }
    if !rows.is_empty() {
        emit(rows, read);
    }
    Ok(read)
}

/// Re-parsea filas con otro perfil. Si nadie más comparte `base`, reutiliza
/// las líneas sin copiarlas.
pub(crate) fn reparse_iter(
    base: Arc<Vec<Row>>,
    overflow: Vec<Row>,
    compiled: &CompiledProfile,
) -> impl Iterator<Item = Row> {
    let lines: Box<dyn Iterator<Item = String>> = match Arc::try_unwrap(base) {
        Ok(rows) => Box::new(rows.into_iter().map(Row::into_raw)),
        Err(shared) => Box::new((0..shared.len()).map(move |i| shared[i].raw().to_string())),
    };
    lines
        .chain(overflow.into_iter().map(Row::into_raw))
        .map(move |line| parse_line(line, compiled))
}

/// Almacén append-only. El grid y los filtros trabajan con índices de fila.
#[derive(Debug, Default)]
pub struct LogStore {
    /// Filas, compartidas con el worker de filtros sin copiarlas.
    base: Arc<Vec<Row>>,
    /// Filas añadidas mientras el worker tenía prestado `base`; vuelven a él
    /// en cuanto lo suelta (`compact`).
    overflow: Vec<Row>,
    /// Fragmento final sin `\n` (línea a medio escribir). Se retiene en
    /// memoria y se antepone a los bytes nuevos del próximo poll, así nunca
    /// se muestra una fila parcial ni duplicada.
    pending: Vec<u8>,
    /// Huella del fichero cargado: sus primeros bytes (hasta `HEAD_LEN`).
    head: Vec<u8>,
    /// Cambia solo cuando las filas se reemplazan (carga, recarga, reparseo).
    /// Un append solo hace crecer `len()`, así los índices ya calculados (y
    /// los resultados del worker) siguen valiendo para las filas que cubren.
    pub epoch: u64,
}

impl LogStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Vacía todo y empieza una época nueva.
    pub fn clear(&mut self) {
        // Vec nuevo: el anterior puede seguir prestado al worker.
        self.base = Arc::default();
        self.overflow = Vec::new();
        self.pending.clear();
        self.head.clear();
        self.epoch += 1;
    }

    pub fn len(&self) -> usize {
        self.base.len() + self.overflow.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn row(&self, i: usize) -> Option<&Row> {
        self.base
            .get(i)
            .or_else(|| self.overflow.get(i.checked_sub(self.base.len())?))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Row> {
        self.base.iter().chain(self.overflow.iter())
    }

    /// Añade filas al final (misma época).
    pub fn extend(&mut self, rows: Vec<Row>) {
        match Arc::get_mut(&mut self.base) {
            Some(base) => {
                base.append(&mut self.overflow);
                base.extend(rows);
            }
            None => self.overflow.extend(rows),
        }
    }

    /// Devuelve a `base` las filas de `overflow` si el worker ya lo soltó.
    pub fn compact(&mut self) {
        if !self.overflow.is_empty()
            && let Some(base) = Arc::get_mut(&mut self.base)
        {
            base.append(&mut self.overflow);
        }
    }

    /// Las filas para el worker, sin copiarlas. Puede cubrir menos de `len()`
    /// si el worker aún tiene el Vec anterior: el resto lo filtra la UI.
    pub fn snapshot(&mut self) -> Arc<Vec<Row>> {
        self.compact();
        Arc::clone(&self.base)
    }

    pub fn head(&self) -> &[u8] {
        &self.head
    }

    /// Amplía la huella con el principio actual del fichero mientras sea más
    /// corta que `HEAD_LEN` (y el principio no haya cambiado).
    pub fn refresh_head(&mut self, head: Vec<u8>) {
        if self.head.len() < HEAD_LEN && head.starts_with(&self.head) {
            self.head = head;
        }
    }

    /// Entrega el fragmento pendiente al hilo de carga (`set_pending` lo repone).
    pub fn take_pending(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }

    pub fn set_pending(&mut self, pending: Vec<u8>) {
        self.pending = pending;
    }

    /// Carga en segundo plano: el fichero ya está abierto, así que se vacían
    /// las filas y se guarda su huella; las filas llegarán por lotes.
    pub fn reset_for_load(&mut self, head: Vec<u8>) {
        self.clear();
        self.head = head;
    }

    /// Saca todas las filas para re-parsearlas en otro hilo y empieza una
    /// época nueva. `pending` y `head` se conservan: el fichero es el mismo.
    pub fn take_rows(&mut self) -> (Arc<Vec<Row>>, Vec<Row>) {
        self.epoch += 1;
        (
            std::mem::take(&mut self.base),
            std::mem::take(&mut self.overflow),
        )
    }

    /// Carga completa con streaming (no carga todo el fichero en memoria).
    /// Rápido para cientos de MB: lee por bloques y parsea al vuelo.
    /// Si el fichero no termina en `\n`, el fragmento final queda en
    /// `pending` a la espera del próximo append (no se muestra parcial).
    /// Todo o nada: si falla (al abrir o leyendo) las filas no cambian.
    /// Devuelve los bytes leídos: el offset del siguiente append (puede
    /// superar el tamaño que tenía al abrir si el fichero crece mientras).
    pub fn load_file(&mut self, path: &Path, compiled: &CompiledProfile) -> std::io::Result<u64> {
        let mut file = File::open(path)?;
        let head = read_head(&mut file)?;
        file.seek(SeekFrom::Start(0))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut carry = Vec::new();
        let mut rows = Vec::new();
        let read = read_lines(&mut reader, &mut carry, compiled, usize::MAX, |batch, _| {
            rows.extend(batch);
            true
        })?;
        self.reset_for_load(head);
        // Sin reserva sobrante: el tail crecerá desde aquí.
        rows.shrink_to_fit();
        self.base = Arc::new(rows);
        self.pending = carry;
        Ok(read)
    }

    /// Compara el fichero en disco con lo ya leído (`offset` bytes) sin leer
    /// el delta. Además del truncado detecta rotaciones en las que el
    /// fichero nuevo ya supera al anterior: cambia su principio (`head`).
    pub fn probe(&self, path: &Path, offset: u64) -> std::io::Result<Probe> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len < offset || !read_head(&mut file)?.starts_with(&self.head) {
            return Ok(Probe::Replaced);
        }
        Ok(if len == offset {
            Probe::Unchanged
        } else {
            Probe::Grew(len - offset)
        })
    }

    /// Lee solo los bytes nuevos desde `offset` (para tail, tras `probe` →
    /// `Grew`). Devuelve el nuevo offset: `offset` + bytes leídos.
    /// Invariante: `offset` son bytes de disco consumidos; el fragmento sin
    /// `\n` final vive en `pending` (memoria), nunca se emite parcial.
    /// Todo o nada: si la lectura falla, filas y `pending` no cambian.
    pub fn append_from_offset(
        &mut self,
        path: &Path,
        offset: u64,
        compiled: &CompiledProfile,
    ) -> std::io::Result<u64> {
        let mut file = File::open(path)?;
        let cur = read_head(&mut file)?;
        if !cur.starts_with(&self.head) {
            // Reemplazado entre `probe` y esta lectura: no se lee nada y el
            // próximo `probe` lo detectará.
            return Ok(offset);
        }
        self.refresh_head(cur);
        file.seek(SeekFrom::Start(offset))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        let mut carry = self.pending.clone();
        let mut rows = Vec::new();
        let read = read_lines(&mut reader, &mut carry, compiled, usize::MAX, |batch, _| {
            rows.extend(batch);
            true
        })?;
        self.pending = carry;
        self.extend(rows);
        Ok(offset + read)
    }

    /// Re-parsea todo con un perfil distinto sin releer el disco. `pending`
    /// se conserva: la línea a medias sigue esperando su final.
    pub fn reparse_with(&mut self, compiled: &CompiledProfile) {
        let (base, overflow) = self.take_rows();
        self.base = Arc::new(reparse_iter(base, overflow, compiled).collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::compile_profile;

    fn test_profile() -> CompiledProfile {
        compile_profile(&crate::profile::LogProfile {
            name: "t".to_string(),
            pattern: r"^(?P<level>DEBUG|INFO)?\s*(?P<msg>.*)$".to_string(),
        })
        .unwrap()
    }

    fn tmp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("logviewer_test_{name}"))
    }

    fn append(p: &Path, bytes: &[u8]) {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(p).unwrap();
        f.write_all(bytes).unwrap();
    }

    fn raw(s: &LogStore, i: usize) -> &str {
        s.row(i).unwrap().raw()
    }

    #[test]
    fn partial_tail_is_not_shown_until_newline() {
        let p = tmp_path("partial.log");
        std::fs::write(&p, b"line1\npart").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        let len = s.load_file(&p, &c).unwrap();
        assert_eq!(s.len(), 1, "el fragmento sin \\n no debe emitirse");
        assert_eq!(raw(&s, 0), "line1");
        // Llega el resto de la línea + otra completa.
        append(&p, b"ial\nline2\n");
        let len2 = s.append_from_offset(&p, len, &c).unwrap();
        assert!(len2 > len);
        assert_eq!(s.len(), 3);
        assert_eq!(raw(&s, 1), "partial");
        assert_eq!(raw(&s, 2), "line2");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn empty_lines_are_kept_and_crlf_stripped() {
        let p = tmp_path("empty.log");
        std::fs::write(&p, b"a\r\n\r\nb\n").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        s.load_file(&p, &c).unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(raw(&s, 0), "a");
        assert_eq!(raw(&s, 1), "");
        assert_eq!(raw(&s, 2), "b");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn reparse_keeps_partial_line() {
        let p = tmp_path("reparse.log");
        std::fs::write(&p, b"INFO line1\npart").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        let off = s.load_file(&p, &c).unwrap();
        let epoch = s.epoch;
        let other = compile_profile(&crate::profile::LogProfile {
            name: "o".to_string(),
            pattern: r"^(?P<msg>.*)$".to_string(),
        })
        .unwrap();
        s.reparse_with(&other);
        assert!(s.epoch > epoch, "el reparseo reemplaza las filas");
        assert_eq!(
            s.row(0).unwrap().cells().collect::<Vec<_>>(),
            ["INFO line1"]
        );
        // Llega el resto de la línea que estaba a medias.
        append(&p, b"ial\n");
        s.append_from_offset(&p, off, &other).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(raw(&s, 1), "partial");
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn probe_detects_rotation_even_if_new_file_is_bigger() {
        let p = tmp_path("rotate.log");
        std::fs::write(&p, b"2026-01-01 old 1\n2026-01-01 old 2\n").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        let off = s.load_file(&p, &c).unwrap();
        assert_eq!(off, std::fs::metadata(&p).unwrap().len());
        assert_eq!(s.probe(&p, off).unwrap(), Probe::Unchanged);
        append(&p, b"2026-01-01 old 3\n");
        assert_eq!(s.probe(&p, off).unwrap(), Probe::Grew(17));
        // Rotado: otro contenido y ya más grande que el offset leído.
        std::fs::write(
            &p,
            b"2026-01-02 new 1\n2026-01-02 new 2\n2026-01-02 new 3\n2026-01-02 new 4\n",
        )
        .unwrap();
        assert_eq!(s.probe(&p, off).unwrap(), Probe::Replaced);
        // Truncado.
        std::fs::write(&p, b"x\n").unwrap();
        assert_eq!(s.probe(&p, off).unwrap(), Probe::Replaced);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn append_after_replacement_reads_nothing() {
        // Reemplazado entre `probe` y la lectura: no se mezclan ficheros.
        let p = tmp_path("race.log");
        std::fs::write(&p, b"a1\na2\n").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        let off = s.load_file(&p, &c).unwrap();
        std::fs::write(&p, b"b1\nb2\nb3\nb4\n").unwrap();
        assert_eq!(s.append_from_offset(&p, off, &c).unwrap(), off);
        assert_eq!(s.len(), 2);
        std::fs::remove_file(&p).ok();
    }

    #[test]
    fn failed_load_keeps_previous_rows() {
        let p = tmp_path("keep.log");
        std::fs::write(&p, b"a\nb\n").unwrap();
        let c = test_profile();
        let mut s = LogStore::new();
        s.load_file(&p, &c).unwrap();
        let epoch = s.epoch;
        assert!(s.load_file(&tmp_path("no_existe.log"), &c).is_err());
        assert_eq!(s.len(), 2);
        assert_eq!(s.epoch, epoch);
        std::fs::remove_file(&p).ok();
    }

    fn rows_of(lines: &[&str]) -> Vec<Row> {
        let c = test_profile();
        lines
            .iter()
            .map(|l| parse_line(l.to_string(), &c))
            .collect()
    }

    #[test]
    fn rows_added_while_shared_go_to_overflow_and_come_back() {
        let mut s = LogStore::new();
        s.extend(rows_of(&["a", "b"]));
        let snap = s.snapshot(); // "el worker" tiene las filas
        s.extend(rows_of(&["c"]));
        assert_eq!(s.len(), 3);
        assert_eq!(raw(&s, 2), "c");
        assert_eq!(s.iter().map(Row::raw).collect::<Vec<_>>(), ["a", "b", "c"]);
        s.compact();
        assert_eq!(s.overflow.len(), 1, "sigue prestado: no se puede fusionar");
        drop(snap);
        s.compact();
        assert!(s.overflow.is_empty());
        assert_eq!(s.base.len(), 3);
        assert!(s.row(3).is_none());
    }

    #[test]
    fn reparse_gives_same_rows_whether_shared_or_not() {
        let other = compile_profile(&crate::profile::LogProfile {
            name: "o".to_string(),
            pattern: r"^(?P<msg>.*)$".to_string(),
        })
        .unwrap();
        let base = Arc::new(rows_of(&["INFO a", "b"]));
        let overflow = rows_of(&["DEBUG c"]);
        let shared = Arc::clone(&base);
        let from_shared: Vec<String> = reparse_iter(Arc::clone(&base), overflow.clone(), &other)
            .map(|r| r.cell(0).to_string())
            .collect();
        drop(shared);
        let from_unique: Vec<String> = reparse_iter(base, overflow, &other)
            .map(|r| r.cell(0).to_string())
            .collect();
        assert_eq!(from_shared, ["INFO a", "b", "DEBUG c"]);
        assert_eq!(from_shared, from_unique);
    }

    #[test]
    fn read_lines_emits_batches_and_keeps_carry() {
        let c = test_profile();
        let mut reader: &[u8] = b"1\n2\n3\n4\n5\nmedia";
        let mut carry = Vec::new();
        let mut batches = Vec::new();
        let read = read_lines(&mut reader, &mut carry, &c, 2, |rows, _| {
            batches.push(rows.len());
            true
        })
        .unwrap();
        assert_eq!(read, 15);
        assert_eq!(batches, [2, 2, 1]);
        assert_eq!(carry, b"media");
        // Cancelado desde `emit`: deja de leer.
        let mut reader: &[u8] = b"1\n2\n3\n4\n";
        let mut calls = 0;
        read_lines(&mut reader, &mut Vec::new(), &c, 1, |_, _| {
            calls += 1;
            false
        })
        .unwrap();
        assert_eq!(calls, 1);
    }
}
