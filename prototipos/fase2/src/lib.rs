//! Protótipos descartáveis do Portão 0 da fase 2. Não é código de produto.
//!
//! Tudo aqui existe para medir riscos (R5, R6, R8...) e é apagado do
//! repositório no fim da etapa 2. Nada disto aceita mouse ou teclado
//! vindos da rede.

pub mod ambiente;
pub mod captura;
pub mod compressor;
pub mod conversor;
pub mod estat;
pub mod inicio;
pub mod injetar;
pub mod janela;
pub mod r8;
pub mod relogio;
pub mod servir;
pub mod tailscale;

/// Erro genérico dos protótipos: uma mensagem basta.
pub type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Embrulho para mandar ponteiros COM a outra thread. Os objetos usados
/// aqui (Media Foundation, Direct3D com proteção de multithread) aceitam
/// chamadas de várias threads.
pub struct Envio<T>(pub T);
unsafe impl<T> Send for Envio<T> {}
unsafe impl<T> Sync for Envio<T> {}
