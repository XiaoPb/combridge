//! GH3220 CSV 落盘。
//!
//! 按 function_id 分文件：不同功能的通道数不同，混写会导致列错位。
//! 首条记录确定列宽；后续记录变宽时新建 `_partN`，不回改表头。
//!
//! 目录结构与 GH3036 保持一致（用户决策，见 `docs/superpowers/plans/2026-11-18-gh-device-unified-ui-redesign.md` §4.5）：
//! `<output_dir>/<功能名>/gh3220_<功能名>_<YYYYMMDD-HHmmss>_<序号>.csv`
//! 例如 `.../data/HR/gh3220_HR_20261118-112800_0.csv`。
//!
//! 首行写 JSON 信息行（与 GH3036 `gh3036/csv_writer.rs:187-192` 同构），
//! 便于事后追溯是哪个设备 / 哪个固件产生的数据。

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::types::Gh3220Record;

/// 文件名序号冲突时的最大顺延次数（同秒多次采集 / 残留同名文件）
const MAX_SEQUENCE_ATTEMPTS: u32 = 100;

pub struct CsvWriter {
    output_dir: PathBuf,
    function_id: u8,
    /// 文件名第 4 段的文件序号（同秒二次采集、数据变宽都会 +1）
    file_seq: u32,
    path: PathBuf,
    file: Option<BufWriter<File>>,
    raw_w: usize,
    agc_w: usize,
    timestamp: String,
    idle_close: Option<Duration>,
    last_write: Instant,
    /// 首行 JSON 信息行（设备名 / 地址 / 版本等），为空则不写
    info_row: String,
}

impl CsvWriter {
    pub fn new(output_dir: &Path, function_id: u8, idle_close_secs: u64) -> Self {
        // 与 GH3036 一致的时间戳分隔符（`%Y%m%d-%H%M%S`）
        let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let idle_close = if idle_close_secs == 0 {
            None
        } else {
            Some(Duration::from_secs(idle_close_secs))
        };
        let path = Self::build_path(output_dir, function_id, &timestamp, 0);

        Self {
            output_dir: output_dir.to_path_buf(),
            function_id,
            file_seq: 0,
            path,
            file: None,
            raw_w: 0,
            agc_w: 0,
            timestamp,
            idle_close,
            last_write: Instant::now(),
            info_row: String::new(),
        }
    }

    /// 设置首行 JSON 信息行。需在首次写入前调用；已打开的文件不受影响。
    pub fn set_info_row(&mut self, info: String) {
        self.info_row = info;
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write(&mut self, rec: &Gh3220Record) -> io::Result<()> {
        if rec.raw.len() > self.raw_w || rec.agc.len() > self.agc_w {
            let first_record = self.raw_w == 0 && self.agc_w == 0;
            self.raw_w = self.raw_w.max(rec.raw.len());
            self.agc_w = self.agc_w.max(rec.agc.len());
            if !first_record {
                self.force_new_file()?;
            }
        }

        if let Some(idle) = self.idle_close {
            if self.file.is_some() && self.last_write.elapsed() > idle {
                self.close_handle();
            }
        }

        self.ensure_open()?;
        let line = self.line(rec);
        if let Some(file) = self.file.as_mut() {
            file.write_all(line.as_bytes())?;
        }
        self.last_write = Instant::now();
        Ok(())
    }

    pub fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }

    pub fn close(&mut self) {
        self.close_handle();
    }

    fn close_handle(&mut self) {
        if let Some(mut file) = self.file.take() {
            let _ = file.flush();
        }
    }

    fn ensure_open(&mut self) -> io::Result<()> {
        if self.file.is_some() {
            return Ok(());
        }
        // 目录创建失败（如安装在 Program Files 下无写权限）必须上抛，
        // 由 manager 转成前端可见的错误，而不是静默丢弃。
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }

        // 计划 G1-S1：文件名第 4 段是「文件序号」，与 GH3036 语义一致。
        // 同秒内二次采集 / 上次遗留的同名文件都算冲突 —— 顺延序号，
        // 绝不追加到别人的文件里（表头只写一次，追加会让列错位）。
        let mut attempts = 0;
        while self.path.exists() && attempts < MAX_SEQUENCE_ATTEMPTS {
            self.file_seq += 1;
            self.path = Self::build_path(
                &self.output_dir,
                self.function_id,
                &self.timestamp,
                self.file_seq,
            );
            attempts += 1;
        }
        if self.path.exists() && attempts >= MAX_SEQUENCE_ATTEMPTS {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "无法为 {} 分配新的文件序号（已尝试 {MAX_SEQUENCE_ATTEMPTS} 次）",
                    self.path.display()
                ),
            ));
        }

        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&self.path)?;
        let mut writer = BufWriter::new(file);
        if !self.info_row.is_empty() {
            writer.write_all(self.info_row.as_bytes())?;
            writer.write_all(b"\n")?;
        }
        writer.write_all(self.header().as_bytes())?;
        self.file = Some(writer);
        Ok(())
    }

    /// 数据变宽时换新文件（计划 G1-S2）。
    ///
    /// 与 GH3036 的 `force_new_file()` 一致：关闭当前句柄，序号 +1，
    /// 下次写入时按新路径重建「信息行 + 表头」。不再使用 `_partN` 后缀。
    fn force_new_file(&mut self) -> io::Result<()> {
        self.close_handle();
        self.file_seq += 1;
        self.path = Self::build_path(
            &self.output_dir,
            self.function_id,
            &self.timestamp,
            self.file_seq,
        );
        self.ensure_open()
    }

    /// `<output_dir>/<功能名>/gh3220_<功能名>_<YYYYMMDD-HHmmss>_<序号>.csv`
    ///
    /// 与 GH3036 的 `gh3036/csv_writer.rs:174-183` 同构：
    /// - 子目录 = 功能名
    /// - 文件名 `gh3220_{name}_{%Y%m%d-%H%M%S}_{文件序号}`，序号始终出现
    /// - 序号在 writer 生命周期内递增：同秒二次采集与数据变宽都换新序号
    fn build_path(output_dir: &Path, function_id: u8, timestamp: &str, file_seq: u32) -> PathBuf {
        let name = super::types::function_name(function_id);
        output_dir
            .join(&name)
            .join(format!("gh3220_{name}_{timestamp}_{file_seq}.csv"))
    }

    fn header(&self) -> String {
        let mut h = String::from("func_id,frame_id");
        for i in 0..self.raw_w {
            h.push_str(&format!(",raw{i}"));
        }
        for i in 0..self.agc_w {
            h.push_str(&format!(",agc{i}"));
        }
        h.push_str(",gs_x,gs_y,gs_z,ts_ms,algo");
        h.push_str(",cap0,cap1,cap2,cap3,temp0,temp1,temp2,temp3");
        h.push_str(",flag2,flag3,flag4,slot_cfg\n");
        h
    }

    fn line(&self, rec: &Gh3220Record) -> String {
        let mut line = format!("{},{}", rec.function_id, rec.frame_id);

        for i in 0..self.raw_w {
            match rec.raw.get(i) {
                Some(v) => line.push_str(&format!(",{}", v & 0x00FF_FFFF)),
                None => line.push(','),
            }
        }
        for i in 0..self.agc_w {
            match rec.agc.get(i) {
                Some(v) => line.push_str(&format!(",{v}")),
                None => line.push(','),
            }
        }

        let gs = rec.gs.unwrap_or([0, 0, 0]);
        line.push_str(&format!(",{},{},{}", gs[0], gs[1], gs[2]));
        line.push_str(&format!(",{}", rec.ts_ms));
        line.push(',');
        line.push_str(&algo_str(&rec.algo));

        let cap = rec.cap.unwrap_or([0; 4]);
        for v in cap {
            line.push_str(&format!(",{v}"));
        }
        let temp = rec.temp.unwrap_or([0; 4]);
        for v in temp {
            line.push_str(&format!(",{v}"));
        }
        for v in &rec.flags[2..5] {
            line.push_str(&format!(",{v}"));
        }
        line.push(',');
        line.push('\n');
        line
    }
}

fn algo_str(algo: &[(u8, i32)]) -> String {
    let mut s = String::new();
    for (i, v) in algo {
        if !s.is_empty() {
            s.push(';');
        }
        s.push_str(&format!("{i}:{v}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(raw: Vec<u32>, agc: Vec<u32>) -> Gh3220Record {
        Gh3220Record {
            function_id: 2,
            frame_id: 7,
            raw,
            agc,
            gs: Some([1, 2, 3]),
            gyro: None,
            cap: None,
            temp: None,
            flags: [0; 5],
            algo: vec![(1, 42)],
            ts_ms: 1234,
        }
    }

    #[test]
    fn writes_header_and_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = CsvWriter::new(dir.path(), 2, 0);
        w.write(&record(vec![1, 2], vec![3, 4])).unwrap();
        w.flush().unwrap();
        w.close();

        let text = std::fs::read_to_string(w.path()).unwrap();
        assert!(text.starts_with("func_id,frame_id,raw0,raw1,agc0,agc1"));
        assert!(text.contains("2,7,1,2,3,4,1,2,3,1234,1:42"));
    }

    /// 目录结构必须与 GH3036 同构：`<output_dir>/<功能名>/gh3220_<功能名>_<ts>_<n>.csv`
    #[test]
    fn path_layout_matches_gh3036() {
        let dir = tempfile::tempdir().unwrap();
        let w = CsvWriter::new(dir.path(), 2, 0);

        let path = w.path();
        // 子目录 = 功能名（HRV，id=2）
        assert_eq!(
            path.parent().unwrap().file_name().unwrap().to_string_lossy(),
            "HRV"
        );
        assert_eq!(
            path.parent().unwrap().parent().unwrap(),
            dir.path(),
            "功能子目录必须位于 output_dir 下"
        );

        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(name.starts_with("gh3220_HRV_"), "实际: {name}");
        assert!(name.ends_with("_0.csv"), "实际: {name}");
        // 完整形态：gh3220_HRV_YYYYMMDD-HHmmss_0.csv（与 GH3036 的 `-` 分隔符一致）
        let rest = name
            .strip_prefix("gh3220_HRV_")
            .unwrap()
            .strip_suffix("_0.csv")
            .unwrap();
        assert_eq!(rest.len(), "YYYYMMDD-HHmmss".len(), "时间戳: {rest}");
        assert_eq!(rest.as_bytes()[8], b'-', "时间戳分隔符应为 '-': {rest}");
    }

    #[test]
    fn unknown_function_falls_back_to_func_n() {
        assert_eq!(super::super::types::function_name(1), "HR");
        assert_eq!(super::super::types::function_name(6), "SPO2");
        assert_eq!(super::super::types::function_name(9), "SOFT_ADT_GREEN");
        assert_eq!(super::super::types::function_name(99), "FUNC99");
    }

    /// 首行 JSON 信息行 + 第二行列名（与 GH3036 同构）
    #[test]
    fn writes_info_row_before_header() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = CsvWriter::new(dir.path(), 1, 0);
        w.set_info_row(r#"{"app":"ComBridge","chip":"GH3220"}"#.to_string());
        w.write(&record(vec![1], vec![1])).unwrap();
        w.flush().unwrap();
        w.close();

        let text = std::fs::read_to_string(w.path()).unwrap();
        let mut lines = text.lines();
        assert_eq!(
            lines.next().unwrap(),
            r#"{"app":"ComBridge","chip":"GH3220"}"#
        );
        assert!(lines.next().unwrap().starts_with("func_id,frame_id,raw0"));
    }

    /// 目录不可写时必须报错，不能静默丢弃（GUI 要据此提示用户）
    #[test]
    fn unwritable_directory_returns_error() {
        // 用一个「文件」当目录，create_dir_all 必然失败
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("HRV");
        std::fs::write(&blocker, b"not a dir").unwrap();

        let mut w = CsvWriter::new(dir.path(), 2, 0);
        let result = w.write(&record(vec![1], vec![1]));
        assert!(result.is_err(), "目录不可写时应返回 Err");
    }

    /// 计划 G1-S2：数据变宽时换新序号文件（不再用 `_partN`），旧文件不被改写
    #[test]
    fn widen_creates_new_file_with_next_seq() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = CsvWriter::new(dir.path(), 2, 0);
        w.write(&record(vec![1], vec![1])).unwrap();
        w.flush().unwrap();
        let first = w.path().to_path_buf();
        let first_text = std::fs::read_to_string(&first).unwrap();

        w.write(&record(vec![1, 2, 3], vec![1, 2, 3])).unwrap();
        w.flush().unwrap();
        w.close();

        let second = w.path().to_path_buf();
        assert_ne!(first, second);
        assert!(
            second.file_name().unwrap().to_string_lossy().ends_with("_1.csv"),
            "第二个文件序号应为 1：{}",
            second.display()
        );
        let text = std::fs::read_to_string(&second).unwrap();
        assert!(text.starts_with("func_id,frame_id,raw0,raw1,raw2,agc0,agc1,agc2"));
        // 旧文件内容保持不变
        assert_eq!(std::fs::read_to_string(&first).unwrap(), first_text);
    }

    #[test]
    fn no_part_suffix_is_ever_emitted() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = CsvWriter::new(dir.path(), 2, 0);
        w.write(&record(vec![1], vec![1])).unwrap();
        w.write(&record(vec![1, 2, 3], vec![1, 2, 3])).unwrap();
        w.flush().unwrap();
        w.close();

        let names: Vec<String> = std::fs::read_dir(dir.path().join("HRV"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names.len(), 2, "实际: {names:?}");
        assert!(
            names.iter().all(|n| !n.contains("_part")),
            "不应再出现 _partN：{names:?}"
        );
    }

    /// 计划 G1-S1：同一秒内两个 writer（两次采集）必须落到不同文件，
    /// 否则第二次会把数据追加到别人的文件里（表头只写一次 → 列错位）。
    #[test]
    fn two_writers_same_second_get_distinct_files() {
        let dir = tempfile::tempdir().unwrap();

        let mut first = CsvWriter::new(dir.path(), 1, 0);
        first.write(&record(vec![1], vec![1])).unwrap();
        first.flush().unwrap();
        first.close();
        let first_path = first.path().to_path_buf();

        let mut second = CsvWriter::new(dir.path(), 1, 0);
        second.write(&record(vec![9, 9], vec![9, 9])).unwrap();
        second.flush().unwrap();
        second.close();
        let second_path = second.path().to_path_buf();

        assert_ne!(first_path, second_path, "同秒两次采集不能落到同一文件");
        assert!(
            second_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("_1.csv"),
            "第二个 writer 应顺延到序号 1：{}",
            second_path.display()
        );

        // 第一个文件不应被第二个 writer 动过
        let first_text = std::fs::read_to_string(&first_path).unwrap();
        assert_eq!(
            first_text.matches("func_id,frame_id").count(),
            1,
            "第一个文件只能有一份表头"
        );
        assert!(
            first_text.contains("2,7,1,1,1,2,3,"),
            "第一个文件应只含自身写入的一行: {first_text}"
        );
    }

    /// 目标路径上已有残留文件时顺延序号，而不是追加（create_new 失败重试）
    #[test]
    fn existing_file_same_second_is_not_appended() {
        let dir = tempfile::tempdir().unwrap();
        let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let occupied = CsvWriter::build_path(dir.path(), 6, &timestamp, 0);
        std::fs::create_dir_all(occupied.parent().unwrap()).unwrap();
        std::fs::write(&occupied, b"previous run\n").unwrap();

        let mut w = CsvWriter::new(dir.path(), 6, 0);
        w.write(&record(vec![1], vec![1])).unwrap();
        w.flush().unwrap();
        w.close();

        assert_ne!(w.path(), occupied.as_path());
        assert_eq!(
            std::fs::read_to_string(&occupied).unwrap(),
            "previous run\n",
            "已存在的文件不得被追加或覆盖"
        );
        assert!(w.path().exists());
    }
}
