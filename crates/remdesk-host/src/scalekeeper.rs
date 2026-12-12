//! O guardião da escala (design de 2026-12-12).
//!
//! Um laço de 2 s, independente da rede, compara o que a sessão quer ([`Want`]) com o arquivo
//! do "antes" (`escala-antes.json`) e manda trocar ou voltar. O arquivo é gravado **antes** de
//! cada troca e só é apagado depois de uma volta que deu certo: se o programa travar ou o
//! desktop reiniciar, a próxima volta acontece assim que a conta do arquivo estiver na tela.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use remdesk_host_core::scale::{
    plan_apply, plan_restore, Ask, Before, Desired, MonScale, SetRel, Want,
};
use tokio::sync::watch;

/// A troca de verdade, e quem está na tela.
pub trait ScaleOps: Send + Sync {
    /// A conta (SID) que está na tela; `None` sem ninguém na conta (tela de login).
    fn user(&self) -> Option<String>;
    fn list(&self) -> Result<Vec<MonScale>, String>;
    fn set(&self, changes: &[SetRel]) -> Result<(), String>;
}

/// O programa comum e o modo dividido: já são o dono.
pub struct DirectOps;

impl ScaleOps for DirectOps {
    fn user(&self) -> Option<String> {
        crate::service::current_user_sid().ok()
    }
    fn list(&self) -> Result<Vec<MonScale>, String> {
        crate::displayscale::list()
    }
    fn set(&self, changes: &[SetRel]) -> Result<(), String> {
        crate::displayscale::set(changes)
    }
}

/// O serviço: a conta da tela, e a troca num processo curto aberto com ela.
pub struct OwnerOps;

/// Quanto o serviço espera o processo da escala.
const CHILD_WAIT: Duration = Duration::from_secs(10);

impl ScaleOps for OwnerOps {
    fn user(&self) -> Option<String> {
        let t = crate::userfiles::session_token().ok()?;
        crate::service::token_sid(t.0).ok()
    }
    fn list(&self) -> Result<Vec<MonScale>, String> {
        let t = crate::userfiles::session_token().map_err(|e| format!("{e:?}"))?;
        let out = crate::clipreader::run_as_user(t.0, &["display-scale", "list"], CHILD_WAIT)?;
        serde_json::from_slice(&out).map_err(|_| "resposta ilegível do processo da escala".into())
    }
    fn set(&self, changes: &[SetRel]) -> Result<(), String> {
        if changes.is_empty() {
            return Ok(());
        }
        let t = crate::userfiles::session_token().map_err(|e| format!("{e:?}"))?;
        let hex = crate::displayscale::encode_arg(changes);
        let out = crate::clipreader::run_as_user(t.0, &["display-scale", "set", &hex], CHILD_WAIT)?;
        let v: serde_json::Value = serde_json::from_slice(&out)
            .map_err(|_| "resposta ilegível do processo da escala".to_string())?;
        if v["ok"].as_bool() == Some(true) {
            Ok(())
        } else {
            Err(v["error"]
                .as_str()
                .unwrap_or("o processo da escala falhou")
                .to_string())
        }
    }
}

/// O que a página mostra: a escala aplicada, ou que não deu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ScaleStatus {
    pub pct: Option<u32>,
    pub failed: bool,
}

pub const FILE: &str = "escala-antes.json";
const ILLEGIBLE: &str = "escala-antes.ilegivel.json";
pub const TICK: Duration = Duration::from_secs(2);
pub const RETRY: Duration = Duration::from_secs(30);

pub struct ScaleKeeper {
    ops: Arc<dyn ScaleOps>,
    dir: PathBuf,
    want: Mutex<Want>,
    /// O degrau aplicado nesta vida do programa (não relista a cada volta do laço).
    applied: Mutex<Option<Ask>>,
    retry_at: Mutex<Option<Instant>>,
    status: watch::Sender<ScaleStatus>,
    wake: (Mutex<bool>, Condvar),
    /// Uma passada por vez: a volta ao parar espera a troca que estiver no meio.
    turn: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ScaleKeeper {
    pub fn new(ops: Arc<dyn ScaleOps>, data_dir: &Path) -> Arc<ScaleKeeper> {
        Arc::new(ScaleKeeper {
            ops,
            dir: data_dir.to_path_buf(),
            want: Mutex::new(Want::new()),
            applied: Mutex::new(None),
            retry_at: Mutex::new(None),
            status: watch::Sender::new(ScaleStatus::default()),
            wake: (Mutex::new(false), Condvar::new()),
            turn: Mutex::new(()),
        })
    }

    /// Muda o que se quer e acorda o laço.
    pub fn with_want<R>(&self, f: impl FnOnce(&mut Want) -> R) -> R {
        let r = f(&mut lock(&self.want));
        *lock(&self.wake.0) = true;
        self.wake.1.notify_one();
        r
    }

    pub fn tick(&self, now: Instant) {
        let _turn = lock(&self.turn);
        let desired = lock(&self.want).desired(now);
        if desired == Desired::Keep {
            return;
        }
        if lock(&self.retry_at).is_some_and(|t| now < t) {
            return;
        }
        if let Err(e) = self.step(desired) {
            *lock(&self.retry_at) = Some(now + RETRY);
            crate::log(&format!("escala: recusada ({e})"));
            self.show(ScaleStatus {
                pct: None,
                failed: true,
            });
        }
    }

    /// O laço, numa thread própria (as operações bloqueiam).
    pub fn spawn(self: &Arc<Self>) {
        let k = self.clone();
        std::thread::spawn(move || loop {
            k.tick(Instant::now());
            let mut woke = lock(&k.wake.0);
            if !*woke {
                woke = k
                    .wake
                    .1
                    .wait_timeout(woke, TICK)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            *woke = false;
        });
    }

    /// Fim da sessão já (serviço parando): volta, mesmo dentro da espera depois de uma falha.
    pub fn release(&self) {
        lock(&self.want).end();
        let _turn = lock(&self.turn);
        *lock(&self.retry_at) = None;
        drop(_turn);
        self.tick(Instant::now());
    }

    pub fn status(&self) -> watch::Receiver<ScaleStatus> {
        self.status.subscribe()
    }

    fn show(&self, s: ScaleStatus) {
        self.status.send_if_modified(|old| {
            let changed = *old != s;
            *old = s;
            changed
        });
    }

    /// O arquivo do antes; ilegível é posto de lado (nunca se aplica por cima de um original
    /// que não deu para ler).
    fn read_file(&self) -> Result<Option<Before>, String> {
        let path = self.dir.join(FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("não consegui ler {FILE}: {e}")),
        };
        match serde_json::from_str(&text) {
            Ok(b) => Ok(Some(b)),
            Err(_) => {
                crate::log(&format!(
                    "escala: {FILE} ilegível; posto de lado como {ILLEGIBLE}"
                ));
                std::fs::rename(&path, self.dir.join(ILLEGIBLE))
                    .map_err(|e| format!("não consegui pôr {FILE} de lado: {e}"))?;
                Ok(None)
            }
        }
    }

    fn write_file(&self, b: &Before) -> Result<(), String> {
        let tmp = self.dir.join(format!("{FILE}.tmp"));
        let text = serde_json::to_string(b).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(&tmp, self.dir.join(FILE)))
            .map_err(|e| format!("não consegui gravar {FILE}: {e}"))
    }

    fn step(&self, desired: Desired) -> Result<(), String> {
        let before = self.read_file()?;
        let Some(sid) = self.ops.user() else {
            return Ok(()); // tela de login: nada a fazer até alguém entrar
        };
        if before.as_ref().is_some_and(|b| b.sid != sid) {
            // o ajuste foi feito em outra conta: não mexe nesta
            if let Desired::Target(_) = desired {
                self.show(ScaleStatus {
                    pct: None,
                    failed: true,
                });
            }
            return Ok(());
        }
        match desired {
            Desired::Keep => Ok(()),
            Desired::Target(p) => {
                if *lock(&self.applied) == Some(p) {
                    return Ok(());
                }
                let mons = self.ops.list()?;
                let (nb, sets) = plan_apply(&mons, before.as_ref(), &sid, p);
                let p_pct = p.pct;
                if let Some(nb) = &nb {
                    self.write_file(nb)?;
                }
                self.ops.set(&sets)?;
                *lock(&self.applied) = Some(p);
                if !sets.is_empty() {
                    crate::log(&format!(
                        "escala: {p_pct}% aplicada ({} monitores)",
                        sets.len()
                    ));
                }
                self.show(ScaleStatus {
                    pct: Some(p_pct),
                    failed: false,
                });
                Ok(())
            }
            Desired::Nothing => {
                *lock(&self.applied) = None;
                if let Some(b) = before {
                    let mons = self.ops.list()?;
                    self.ops.set(&plan_restore(&mons, &b))?;
                    std::fs::remove_file(self.dir.join(FILE))
                        .map_err(|e| format!("não consegui apagar {FILE}: {e}"))?;
                    crate::log("escala: devolvida");
                }
                self.show(ScaleStatus::default());
                Ok(())
            }
        }
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;

    /// Monitores na memória; anota cada troca e se o arquivo do antes existia nessa hora.
    pub struct FakeOps {
        pub mons: Mutex<Vec<MonScale>>,
        pub user: Mutex<Option<String>>,
        pub fail_set: std::sync::atomic::AtomicBool,
        pub calls: Mutex<Vec<String>>,
        pub file: PathBuf,
        /// A próxima troca espera aqui (uma vez só).
        pub hold: Mutex<Option<Arc<std::sync::Barrier>>>,
    }

    impl FakeOps {
        pub fn new(dir: &Path) -> Arc<FakeOps> {
            Arc::new(FakeOps {
                mons: Mutex::new(vec![
                    MonScale {
                        id: "m1".into(),
                        name: "\\\\.\\DISPLAY1".into(),
                        min_rel: 0,
                        cur_rel: 0,
                        max_rel: 5,
                        width: 2560,
                    },
                    MonScale {
                        id: "m2".into(),
                        name: "\\\\.\\DISPLAY2".into(),
                        min_rel: -2,
                        cur_rel: -4,
                        max_rel: 2,
                        width: 1920,
                    },
                ]),
                user: Mutex::new(Some("S-1".into())),
                fail_set: Default::default(),
                calls: Mutex::new(Vec::new()),
                file: dir.join(FILE),
                hold: Mutex::new(None),
            })
        }
        pub fn rels(&self) -> Vec<i32> {
            lock(&self.mons).iter().map(|m| m.cur_rel).collect()
        }
        pub fn sets(&self) -> usize {
            lock(&self.calls)
                .iter()
                .filter(|c| c.starts_with("set"))
                .count()
        }
    }

    impl ScaleOps for FakeOps {
        fn user(&self) -> Option<String> {
            lock(&self.user).clone()
        }
        fn list(&self) -> Result<Vec<MonScale>, String> {
            lock(&self.calls).push("list".into());
            Ok(lock(&self.mons).clone())
        }
        fn set(&self, changes: &[SetRel]) -> Result<(), String> {
            lock(&self.calls).push(format!("set file={}", self.file.exists()));
            let hold = lock(&self.hold).take();
            if let Some(b) = hold {
                b.wait();
            }
            if self.fail_set.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("recusado".into());
            }
            for c in changes {
                if let Some(m) = lock(&self.mons).iter_mut().find(|m| m.id == c.id) {
                    m.cur_rel = c.rel;
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeOps;
    use super::*;
    use std::sync::atomic::Ordering;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("remdesk-escala-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn keeper(tag: &str) -> (Arc<ScaleKeeper>, Arc<FakeOps>, PathBuf) {
        let d = dir(tag);
        let ops = FakeOps::new(&d);
        (ScaleKeeper::new(ops.clone(), &d), ops, d)
    }

    fn pede(k: &ScaleKeeper, t: Option<u32>, now: Instant) {
        k.with_want(|w| {
            w.login(now);
            w.attached();
            w.request(t.map(|pct| Ask { pct, min_w: 0 }), now);
        });
    }

    fn antes(d: &Path) -> Before {
        serde_json::from_str(&std::fs::read_to_string(d.join(FILE)).unwrap()).unwrap()
    }

    #[test]
    fn aplica_grava_o_antes_antes_de_trocar() {
        let (k, ops, d) = keeper("aplica");
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        assert_eq!(ops.rels(), vec![2, 0]);
        assert_eq!(lock(&ops.calls).last().unwrap(), "set file=true");
        assert_eq!(antes(&d).mons[1].before_rel, -4);
        assert_eq!(
            *k.status().borrow(),
            ScaleStatus {
                pct: Some(150),
                failed: false
            }
        );
    }

    #[test]
    fn volta_e_apaga_o_arquivo() {
        let (k, ops, d) = keeper("volta");
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        k.with_want(|w| w.end());
        k.tick(t + S(1));
        assert_eq!(ops.rels(), vec![0, -4]);
        assert!(!d.join(FILE).exists());
        assert_eq!(*k.status().borrow(), ScaleStatus::default());
    }

    #[test]
    fn antes_nao_e_regravado_numa_segunda_troca() {
        let (k, ops, d) = keeper("segunda");
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        pede(&k, Some(125), t + S(1));
        k.tick(t + S(1));
        assert_eq!(ops.rels(), vec![1, -1]);
        let b = antes(&d);
        assert_eq!((b.mons[0].before_rel, b.mons[1].before_rel), (0, -4));
    }

    #[test]
    fn sem_ninguem_na_conta_nada_acontece() {
        let (k, ops, _d) = keeper("ninguem");
        *lock(&ops.user) = None;
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        assert!(lock(&ops.calls).is_empty());
    }

    #[test]
    fn arquivo_de_outra_conta_nao_e_tocado() {
        let (k, ops, d) = keeper("outra");
        let outro = r#"{"sid":"S-OUTRO","mons":[{"id":"m1","before_rel":0,"applied_rel":2}]}"#;
        std::fs::write(d.join(FILE), outro).unwrap();
        let t = Instant::now();
        k.tick(t); // nada pedido: seria a volta
        pede(&k, Some(150), t);
        k.tick(t + S(1));
        assert_eq!(ops.sets(), 0);
        assert_eq!(std::fs::read_to_string(d.join(FILE)).unwrap(), outro);
        assert!(k.status().borrow().failed);
    }

    #[test]
    fn falha_espera_30_s() {
        let (k, ops, _d) = keeper("falha");
        ops.fail_set.store(true, Ordering::Relaxed);
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        assert!(k.status().borrow().failed);
        k.tick(t + S(10));
        assert_eq!(ops.sets(), 1);
        ops.fail_set.store(false, Ordering::Relaxed);
        k.tick(t + S(31));
        assert_eq!(ops.sets(), 2);
        assert_eq!(ops.rels(), vec![2, 0]);
    }

    #[test]
    fn programa_reiniciado_com_arquivo_volta_sozinho() {
        let (k, ops, d) = keeper("reinicio");
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        // o programa "travou": um guardião novo, com o arquivo e os monitores como ficaram
        let k2 = ScaleKeeper::new(ops.clone(), &d);
        k2.tick(t + S(1));
        assert_eq!(ops.rels(), vec![0, -4]);
        assert!(!d.join(FILE).exists());
    }

    #[test]
    fn arquivo_ilegivel_e_posto_de_lado() {
        let (k, ops, d) = keeper("ilegivel");
        std::fs::write(d.join(FILE), "{lixo").unwrap();
        let t = Instant::now();
        k.tick(t);
        assert!(d.join(ILLEGIBLE).exists());
        assert!(!d.join(FILE).exists() || antes(&d).sid == "S-1");
        pede(&k, Some(150), t + S(1));
        k.tick(t + S(1));
        assert_eq!(ops.rels(), vec![2, 0]);
    }

    #[test]
    fn monitor_que_sumiu_nao_impede_a_volta() {
        let (k, ops, d) = keeper("sumiu");
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        lock(&ops.mons).truncate(1);
        k.with_want(|w| w.end());
        k.tick(t + S(1));
        assert_eq!(ops.rels(), vec![0]);
        assert!(!d.join(FILE).exists());
    }

    #[test]
    fn release_volta_mesmo_dentro_da_espera() {
        let (k, ops, d) = keeper("release");
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        // a volta falha uma vez e entra na espera de 30 s
        ops.fail_set.store(true, Ordering::Relaxed);
        k.with_want(|w| w.end());
        k.tick(Instant::now());
        ops.fail_set.store(false, Ordering::Relaxed);
        k.release();
        assert_eq!(ops.rels(), vec![0, -4]);
        assert!(!d.join(FILE).exists());
    }

    #[test]
    fn parar_no_meio_de_uma_troca_espera_ela_e_volta() {
        let (k, ops, d) = keeper("meio");
        let t = Instant::now();
        pede(&k, Some(150), t);
        let gate = Arc::new(std::sync::Barrier::new(2));
        *lock(&ops.hold) = Some(gate.clone());
        let ka = k.clone();
        let a = std::thread::spawn(move || ka.tick(Instant::now()));
        while ops.sets() == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        // a troca para 150% está presa no meio; o serviço para
        let kb = k.clone();
        let b = std::thread::spawn(move || kb.release());
        std::thread::sleep(Duration::from_millis(150));
        gate.wait();
        a.join().unwrap();
        b.join().unwrap();
        assert_eq!(ops.rels(), vec![0, -4]);
        assert!(!d.join(FILE).exists());
    }

    #[test]
    fn troca_entre_aparelhos_que_falhou_ainda_volta() {
        let (k, ops, d) = keeper("troca-falhou");
        let t = Instant::now();
        pede(&k, Some(150), t);
        k.tick(t);
        // o computador da empresa pede 125%, e o Windows recusa
        ops.fail_set.store(true, Ordering::Relaxed);
        pede(&k, Some(125), t + S(1));
        k.tick(t + S(1));
        assert_eq!(ops.rels(), vec![2, 0]);
        ops.fail_set.store(false, Ordering::Relaxed);
        k.with_want(|w| w.end());
        k.tick(t + S(40));
        assert_eq!(ops.rels(), vec![0, -4]);
        assert!(!d.join(FILE).exists());
    }
}
