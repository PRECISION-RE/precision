use std::fmt;
use std::sync::Arc;

use bytes::Bytes;
use connectrpc::dispatcher::{RequestStream, StreamingResult, UnaryResult};
use connectrpc::{Dispatcher, MethodDescriptor, Payload, RequestContext, Router};

use connectrpc::CodecFormat;

use crate::constants::TASK_HEADER;
use crate::tasks::{FollowedAnswer, TaskRuntime};

/// The dispatcher the daemon serves: the built-in services first, then the services contributed at run time.
///
/// The built-in services are registered through the generated and documented paths. A service an extension
/// contributes at run time goes through [`ApiDispatcher::contribute`], and a path the built-in services answer is
/// never taken from them: they are asked first.
/// A unary request that states a task is followed by the runtime of the tasks, which can cancel it.
pub struct ApiDispatcher {
    builtin: Router,
    extensions: Vec<Arc<dyn Dispatcher>>,
    tasks: Option<TaskRuntime>,
}

impl ApiDispatcher {
    /// A dispatcher that serves `builtin` and nothing else yet.
    #[must_use]
    pub fn new(builtin: Router) -> Self {
        Self {
            builtin,
            extensions: Vec::new(),
            tasks: None,
        }
    }

    /// Follows in `tasks` the requests that state a task.
    #[must_use]
    pub(crate) fn following(mut self, tasks: TaskRuntime) -> Self {
        self.tasks = Some(tasks);
        self
    }

    /// Adds the services of `dispatcher`, asked after the built-in ones and after those added before.
    pub fn contribute(&mut self, dispatcher: Arc<dyn Dispatcher>) {
        self.extensions.push(dispatcher);
    }

    /// The dispatcher that answers `path`, the built-in one first.
    fn answering(&self, path: &str) -> &dyn Dispatcher {
        if self.builtin.lookup(path).is_some() {
            return &self.builtin;
        }
        self.extensions
            .iter()
            .find(|extension| extension.lookup(path).is_some())
            .map_or(&self.builtin as &dyn Dispatcher, |extension| {
                extension.as_ref()
            })
    }
}

impl fmt::Debug for ApiDispatcher {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ApiDispatcher")
            .field("extensions", &self.extensions.len())
            .finish_non_exhaustive()
    }
}

impl Dispatcher for ApiDispatcher {
    fn lookup(&self, path: &str) -> Option<MethodDescriptor> {
        self.builtin.lookup(path).or_else(|| {
            self.extensions
                .iter()
                .find_map(|extension| extension.lookup(path))
        })
    }

    fn call_unary(
        &self,
        path: &str,
        mut ctx: RequestContext,
        request: Payload,
        format: CodecFormat,
    ) -> UnaryResult {
        ctx.extensions_mut().insert(format);
        let followed = self.tasks.as_ref().and_then(|tasks| {
            let id = ctx.headers().get(TASK_HEADER)?.to_str().ok()?;
            let method = path.rsplit('/').next().unwrap_or(path);
            tasks.follow(id, &format!("{method} is running"))
        });
        let Some(followed) = followed else {
            return self.answering(path).call_unary(path, ctx, request, format);
        };
        let answer = followed.enter(|| self.answering(path).call_unary(path, ctx, request, format));
        Box::pin(FollowedAnswer::new(answer, followed))
    }

    fn call_server_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        request: Bytes,
        format: CodecFormat,
    ) -> StreamingResult {
        self.answering(path)
            .call_server_streaming(path, ctx, request, format)
    }

    fn call_client_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        requests: RequestStream,
        format: CodecFormat,
    ) -> UnaryResult {
        self.answering(path)
            .call_client_streaming(path, ctx, requests, format)
    }

    fn call_bidi_streaming(
        &self,
        path: &str,
        ctx: RequestContext,
        requests: RequestStream,
        format: CodecFormat,
    ) -> StreamingResult {
        self.answering(path)
            .call_bidi_streaming(path, ctx, requests, format)
    }
}
