//! A listener of the tests on the name of an endpoint: it behaves as its script says and records what it receives.

use std::convert::Infallible;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::Bytes;
use http::{Request, Response};
use hyper::body::{Body, Frame, Incoming};
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo};
use interprocess::local_socket::tokio::Listener;
use interprocess::local_socket::traits::tokio::Listener as _;
use interprocess::local_socket::{ListenerOptions, Name};
use precision_transport::constants::{CHALLENGE_HEADER, IDENTITY_PATH};
use precision_transport::{EndpointName, EndpointRecord};
use tokio::sync::Notify;
use tokio::task::{JoinHandle, JoinSet};

use crate::constants::{BIND_ATTEMPTS, BIND_PAUSE, FLOOD_BYTES};

/// How a [`ScriptedPeer`] answers.
#[derive(Debug, Clone)]
pub(crate) enum Script {
    /// Another program: it answers every request with an empty document, so it proves nothing.
    Stranger,
    /// Another program that takes every request and never answers.
    Silent,
    /// Another program whose answer is longer than any proof and never ends.
    Flood,
    /// Another program that closes the connection instead of answering.
    HangUp,
    /// A daemon that holds the nonce of the record and dies as soon as a request reaches it.
    DiesOnTheRequest(EndpointRecord),
}

/// A listener on the name of an endpoint, stopped when it is dropped.
pub(crate) struct ScriptedPeer {
    received: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

impl ScriptedPeer {
    /// Listens on `name`, waiting for the former holder of the name to give it up.
    pub(crate) async fn listen(directory: &Path, name: &EndpointName, script: Script) -> Self {
        let mut attempts = 1;
        let listener = loop {
            let options = ListenerOptions::new().name(socket_name(directory, name));
            match options.create_tokio() {
                Ok(listener) => break listener,
                Err(error) => assert!(attempts < BIND_ATTEMPTS, "the name stays taken: {error}"),
            }
            attempts += 1;
            tokio::time::sleep(BIND_PAUSE).await;
        };
        let received = Arc::new(Mutex::new(Vec::new()));
        let task = tokio::spawn(accept(listener, script, Arc::clone(&received)));
        Self { received, task }
    }

    /// The paths of the requests it received, in the order of their arrival.
    pub(crate) fn received(&self) -> Vec<String> {
        self.received.lock().unwrap().clone()
    }

    /// The paths of the requests it received besides the identity request.
    pub(crate) fn requests_of_the_product(&self) -> Vec<String> {
        let mut paths = self.received();
        paths.retain(|path| path != IDENTITY_PATH);
        paths
    }
}

impl Drop for ScriptedPeer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(windows)]
fn socket_name(_directory: &Path, name: &EndpointName) -> Name<'static> {
    use interprocess::local_socket::{GenericNamespaced, ToNsName};

    name.as_str()
        .to_ns_name::<GenericNamespaced>()
        .unwrap()
        .into_owned()
}

#[cfg(unix)]
fn socket_name(directory: &Path, name: &EndpointName) -> Name<'static> {
    use interprocess::local_socket::{GenericFilePath, ToFsName};

    directory
        .join(format!("{}.sock", name.as_str()))
        .to_fs_name::<GenericFilePath>()
        .unwrap()
        .into_owned()
}

/// Serves each connection by the script until the task is aborted, which closes every connection.
async fn accept(listener: Listener, script: Script, received: Arc<Mutex<Vec<String>>>) {
    let mut connections = JoinSet::new();
    loop {
        let stream = listener.accept().await.unwrap();
        let script = script.clone();
        let received = Arc::clone(&received);
        connections.spawn(async move {
            let ended = Arc::new(Notify::new());
            let end = Arc::clone(&ended);
            let service = service_fn(move |request: Request<Incoming>| {
                received
                    .lock()
                    .unwrap()
                    .push(request.uri().path().to_owned());
                answer(script.clone(), request, Arc::clone(&end))
            });
            let builder = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new());
            let connection = builder.serve_connection(TokioIo::new(stream), service);
            tokio::select! {
                _ = connection => {}
                () = ended.notified() => {}
            }
        });
    }
}

async fn answer(
    script: Script,
    request: Request<Incoming>,
    end: Arc<Notify>,
) -> Result<Response<ScriptedBody>, Infallible> {
    let whole = |bytes: Bytes| Response::new(ScriptedBody::Whole(Some(bytes)));
    match script {
        Script::Stranger => Ok(whole(Bytes::from_static(b"{}"))),
        Script::Silent => std::future::pending().await,
        Script::Flood => Ok(Response::new(ScriptedBody::Unended(Some(Bytes::from(
            vec![b'0'; FLOOD_BYTES],
        ))))),
        Script::HangUp => {
            end.notify_one();
            std::future::pending().await
        }
        Script::DiesOnTheRequest(record) => {
            if request.uri().path() == IDENTITY_PATH {
                let challenge = request.headers()[CHALLENGE_HEADER].to_str().unwrap();
                Ok(whole(Bytes::from(record.proof(challenge))))
            } else {
                end.notify_one();
                std::future::pending().await
            }
        }
    }
}

/// The body of a scripted answer.
enum ScriptedBody {
    /// One chunk, then the end.
    Whole(Option<Bytes>),
    /// One chunk, then nothing and no end.
    Unended(Option<Bytes>),
}

impl Body for ScriptedBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            Self::Whole(chunk) => Poll::Ready(chunk.take().map(|data| Ok(Frame::data(data)))),
            Self::Unended(chunk) => chunk.take().map_or(Poll::Pending, |data| {
                Poll::Ready(Some(Ok(Frame::data(data))))
            }),
        }
    }
}
