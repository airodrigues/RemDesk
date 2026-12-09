//! Roda o programa de verdade e confere o que ele diz e com que código sai.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_remdesk-agent");
const PRAZO: Duration = Duration::from_secs(20);

/// Grava um arquivo de configuração na pasta temporária dos testes.
fn arquivo(nome: &str, conteudo: &[u8]) -> PathBuf {
    let caminho = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(nome);
    std::fs::write(&caminho, conteudo).unwrap();
    caminho
}

/// O programa em execução. É morto ao sair do teste, mesmo em pânico, para
/// não ficar um agente esquecido segurando a porta.
struct Filho(Child);

impl Drop for Filho {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn iniciar(args: &[&str]) -> Filho {
    let child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    Filho(child)
}

/// Roda o programa até ele terminar sozinho. Se não terminar, o teste falha.
fn rodar(args: &[&str]) -> Output {
    let mut filho = iniciar(args);
    let inicio = Instant::now();
    while filho.0.try_wait().unwrap().is_none() {
        assert!(
            inicio.elapsed() < PRAZO,
            "o programa não terminou: {args:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    filho
        .0
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut stdout)
        .unwrap();
    filho
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_end(&mut stderr)
        .unwrap();
    Output {
        status: filho.0.wait().unwrap(),
        stdout,
        stderr,
    }
}

/// Confere que o programa saiu com código 1, sem nada na saída normal, e
/// devolve o que ele escreveu na saída de erro.
fn falhou(saida: &Output) -> String {
    let erro = String::from_utf8(saida.stderr.clone()).expect("saída de erro que não é UTF-8");
    assert_eq!(saida.status.code(), Some(1), "{erro}");
    assert!(saida.stdout.is_empty());
    erro
}

#[test]
fn sem_config_mostra_o_uso_e_sai_com_1() {
    let config = arquivo("uso.json", br#"{"broadcast":"192.0.2.255"}"#);
    let config = config.to_str().unwrap();
    for args in [
        vec![],
        vec!["--config"],
        vec![config],
        vec!["--config", config, "sobrando"],
        vec!["--outra", config],
    ] {
        let erro = falhou(&rodar(&args));
        assert!(
            erro.contains("Uso: remdesk-agent --config <arquivo.json>"),
            "{args:?}: {erro}"
        );
    }
}

#[test]
fn arquivo_inexistente_sai_com_1() {
    let caminho = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("nao-existe.json");
    let erro = falhou(&rodar(&["--config", caminho.to_str().unwrap()]));
    assert!(
        erro.contains("Não foi possível ler o arquivo de configuração"),
        "{erro}"
    );
    assert!(erro.contains("nao-existe.json"), "{erro}");
}

#[test]
fn configuracao_invalida_sai_com_1() {
    let quebrado = arquivo("quebrado.json", b"{");
    let erro = falhou(&rodar(&["--config", quebrado.to_str().unwrap()]));
    assert!(erro.contains("Configuração inválida"), "{erro}");
    assert!(erro.contains("quebrado.json"), "{erro}");

    let repetido = arquivo(
        "repetido.json",
        br#"{"broadcast":"192.0.2.255","machines":[
            {"id":"pc","name":"A","mac":"AA:BB:CC:DD:EE:FF","ip":"192.0.2.10"},
            {"id":"pc","name":"B","mac":"AA:BB:CC:DD:EE:FF","ip":"192.0.2.10"}]}"#,
    );
    let erro = falhou(&rodar(&["--config", repetido.to_str().unwrap()]));
    assert!(erro.contains("Identificador \"pc\" repetido"), "{erro}");
}

#[test]
fn porta_ocupada_sai_com_1() {
    let ocupante = TcpListener::bind("0.0.0.0:0").unwrap();
    let porta = ocupante.local_addr().unwrap().port();
    let config = arquivo(
        "ocupada.json",
        format!(r#"{{"port":{porta},"broadcast":"192.0.2.255"}}"#).as_bytes(),
    );
    let erro = falhou(&rodar(&["--config", config.to_str().unwrap()]));
    assert!(
        erro.contains(&format!("não foi possível abrir a porta {porta}")),
        "{erro}"
    );
}

/// Pedido HTTP feito à mão; devolve a resposta inteira.
fn pedir(porta: u16, caminho: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", porta)).unwrap();
    stream.set_read_timeout(Some(PRAZO)).unwrap();
    write!(
        stream,
        "GET {caminho} HTTP/1.1\r\nHost: 127.0.0.1:{porta}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut resposta = String::new();
    stream.read_to_string(&mut resposta).unwrap();
    resposta
}

/// O arquivo pode vir com a marca que o Bloco de Notas e o PowerShell põem
/// no começo de arquivos UTF-8. A porta 0 deixa o sistema escolher uma livre.
#[test]
fn sobe_serve_a_pagina_e_sonda_as_maquinas() {
    let mut conteudo = vec![0xEF, 0xBB, 0xBF];
    conteudo.extend_from_slice(
        br#"{"port":0,"broadcast":"127.255.255.255","allow_loopback":true,"machines":[
            {"id":"pc","name":"Este PC","mac":"AA:BB:CC:DD:EE:FF","ip":"127.0.0.1"}]}"#,
    );
    let config = arquivo("sobe.json", &conteudo);
    let mut filho = iniciar(&["--config", config.to_str().unwrap()]);

    // O programa diz em que endereço está atendendo.
    let mut linhas = BufReader::new(filho.0.stdout.take().unwrap()).lines();
    let porta: u16 = loop {
        let linha = linhas
            .next()
            .expect("o programa terminou sem dizer o endereço")
            .unwrap();
        if let Some(resto) = linha.split("http://127.0.0.1:").nth(1) {
            let digitos: String = resto.chars().take_while(char::is_ascii_digit).collect();
            break digitos.parse().unwrap();
        }
    };
    assert_ne!(porta, 0);

    let pagina = pedir(porta, "/");
    assert!(pagina.starts_with("HTTP/1.1 200"), "{pagina}");
    assert!(pagina.contains("<title>RemDesk</title>"));

    // A sondagem está rodando: a própria máquina responde ao ping.
    let inicio = Instant::now();
    loop {
        let status = pedir(porta, "/api/status");
        assert!(status.contains("\"name\":\"Este PC\""), "{status}");
        if status.contains("\"state\":\"on\"") {
            break;
        }
        assert!(
            inicio.elapsed() < PRAZO,
            "a máquina não passou a ligada: {status}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}
