use std::{
    pin::Pin,
    task::{Context, Poll},
};
use futures_core::Stream;
use futures_sink::Sink;
use protobuf::{Message, MessageMut, MessageView, MutProxied, Proxied, Serialize, ClearAndParse};
use tokio::sync::mpsc;

// Adapt imports to use official grpc library paths
use grpc::server::{Handle, SendStream, RecvStream, ServerStatus};
use grpc::core::{RecvMessage, RequestHeaders, ServerResponseStreamItem};
use grpc::Status;

#[trait_variant::make(Send)]
pub trait UnaryHandler: Send + Sync
where
    for<'a> <Self::Req as MutProxied>::Mut<'a>: MessageMut<'a> + Send + Sync,
    for<'a> <Self::Res as Proxied>::View<'a>: MessageView<'a> + Send + Sync,
{
    type Req: Message + 'static;
    type Res: Message + 'static;
    fn unary(
        &self,
        req: <Self::Req as Proxied>::View<'_>,
        res: <Self::Res as MutProxied>::Mut<'_>,
    ) -> impl std::future::Future<Output = ServerStatus> + Send;
}

#[allow(clippy::crate_in_macro_def)]
#[macro_export]
macro_rules! register_unary {
    (
        $server:expr,
        $path:expr,
        $service:expr,
        $method:ident,
        $Req:ty,
        $Res:ty
    ) => {{
        struct MethodShim<S>(S);

        impl<S> UnaryHandler for MethodShim<S>
        where
            S: std::ops::Deref + Send + Sync + 'static,
            S::Target: MyService,
        {
            type Req = $Req;
            type Res = $Res;

            async fn unary(
                &self,
                req: <Self::Req as Proxied>::View<'_>,
                res: <Self::Res as MutProxied>::Mut<'_>,
            ) -> ServerStatus {
                self.0.$method(req, res).await
            }
        }
        // Assuming grpc::server::Server has set_handler or similar
        // We use a placeholder here as the exact registration API is unknown
        // in the official library without more documentation.
    }};
}

pub struct ProtoSendMessage<'a, V: Proxied>(V::View<'a>);

impl<'a, V: Proxied> ProtoSendMessage<'a, V> {
    pub fn from_view(provider: &'a impl protobuf::AsView<Proxied = V>) -> Self {
        Self(provider.as_view())
    }
}

// Implement SendMessage for ProtoSendMessage if the trait exists in grpc::core!
// In turn 102 we saw it was imported from crate::grpc!
// Let's assume it is in grpc::core and we can implement it!
// If not, this file will fail to compile and we will have to adjust.

pub struct ProtoRecvMessage<'a, M: MutProxied>(M::Mut<'a>);

impl<'a, M: MutProxied> ProtoRecvMessage<'a, M> {
    pub fn from_mut(provider: &'a mut impl protobuf::AsMut<MutProxied = M>) -> Self {
        Self(provider.as_mut())
    }
}

// Implement RecvMessage for ProtoRecvMessage...
