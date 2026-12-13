// Copyright 2022 The AccessKit Authors. All rights reserved.
// Licensed under the Apache License, Version 2.0 (found in
// the LICENSE-APACHE file) or the MIT license (found in
// the LICENSE-MIT file), at your option.

use crate::{
    atspi::{ObjectId, cache_path, interfaces::*},
    context::get_or_init_app_context,
    executor::{Executor, Task},
};
use accesskit_atspi_common::{
    DocumentEvent, FullNodeId, NodeIdOrRoot, ObjectEvent, PlatformNode, PlatformRoot, Property,
    WindowEvent,
};
use atspi::{
    Interface, InterfaceSet, ObjectRefOwned,
    events::EventBodyBorrowed,
    proxy::{bus::BusProxy, socket::SocketProxy},
};
use std::{
    env::var,
    sync::{Arc, OnceLock},
};
use zbus::{
    Address, Connection, Result,
    connection::Builder,
    names::{BusName, InterfaceName, MemberName, OwnedUniqueName},
    zvariant::{Str, Value},
};

pub(crate) struct Bus {
    conn: Connection,
    _task: Task<()>,
    socket_proxy: SocketProxy<'static>,
    desktop: Arc<OnceLock<ObjectRefOwned>>,
}

impl Bus {
    pub(crate) async fn new(
        session_bus: &Connection,
        executor: &Executor<'_>,
    ) -> zbus::Result<Self> {
        let address = match var("AT_SPI_BUS_ADDRESS") {
            Ok(address) if !address.is_empty() => address,
            _ => BusProxy::new(session_bus).await?.get_address().await?,
        };
        let address: Address = address.as_str().try_into()?;
        Self::connect(address, executor).await
    }

    async fn connect(address: Address, executor: &Executor<'_>) -> zbus::Result<Self> {
        let node = PlatformRoot::new(get_or_init_app_context());
        let conn = Builder::address(address)?
            .internal_executor(false)
            // Builder waits for the method dispatcher to listen. Starting it
            // lazily can lose the first query triggered by registry embedding.
            .serve_at(ObjectId::Root.path(), ApplicationInterface(node))?
            .build()
            .await?;
        let conn_copy = conn.clone();
        let _task = executor.spawn(
            async move {
                loop {
                    conn_copy.executor().tick().await;
                }
            },
            "accesskit_atspi_bus_task",
        );
        let socket_proxy = SocketProxy::new(&conn).await?;
        let mut bus = Bus {
            conn,
            _task,
            socket_proxy,
            desktop: Arc::new(OnceLock::new()),
        };
        bus.register_root_node().await?;
        Ok(bus)
    }

    fn unique_name(&self) -> &OwnedUniqueName {
        self.conn.unique_name().unwrap()
    }

    async fn register_root_node(&mut self) -> Result<()> {
        let node = PlatformRoot::new(get_or_init_app_context());
        let path = ObjectId::Root.path();
        let dbus = zbus::fdo::DBusProxy::new(&self.conn).await?;
        let destination = self.socket_proxy.inner().destination();
        // Embed normally activates the registry. Resolve its desktop without
        // requiring it to have been running before this connection started.
        let registry = match dbus.get_name_owner(destination.to_owned()).await {
            Err(zbus::fdo::Error::NameHasNoOwner(_)) => {
                if let BusName::WellKnown(name) = destination {
                    dbus.start_service_by_name(name.clone(), 0).await?;
                }
                dbus.get_name_owner(destination.to_owned()).await?
            }
            result => result?,
        };

        if self
            .conn
            .object_server()
            .at(
                path,
                RootAccessibleInterface::new(
                    self.unique_name().to_owned(),
                    node.clone(),
                    Arc::clone(&self.desktop),
                    ObjectId::Root.to_address(registry.inner()),
                ),
            )
            .await?
        {
            // Embed announces the application before its reply arrives.
            let desktop = self
                .socket_proxy
                .embed(&(self.unique_name().as_str(), ObjectId::Root.path().into()))
                .await?;
            let _ = self.desktop.set(desktop);

            self.conn
                .object_server()
                .at(
                    cache_path(),
                    CacheInterface::new(
                        self.unique_name().to_owned(),
                        node,
                        Arc::clone(&self.desktop),
                    ),
                )
                .await?;
        }

        Ok(())
    }

    pub(crate) async fn register_interfaces(
        &self,
        node: PlatformNode,
        new_interfaces: InterfaceSet,
    ) -> zbus::Result<()> {
        let path = ObjectId::from(&node).path();
        let bus_name = self.unique_name().to_owned();
        if new_interfaces.contains(Interface::Accessible) {
            self.register_interface(
                &path,
                NodeAccessibleInterface::new(bus_name.clone(), node.clone()),
            )
            .await?;
        }
        if new_interfaces.contains(Interface::Action) {
            self.register_interface(&path, ActionInterface::new(node.clone()))
                .await?;
        }
        if new_interfaces.contains(Interface::Component) {
            self.register_interface(
                &path,
                ComponentInterface::new(bus_name.clone(), node.clone()),
            )
            .await?;
        }
        if new_interfaces.contains(Interface::Document) {
            self.register_interface(&path, DocumentInterface::new(node.clone()))
                .await?;
        }
        if new_interfaces.contains(Interface::EditableText) {
            self.register_interface(&path, EditableTextInterface::new(node.clone()))
                .await?;
        }
        if new_interfaces.contains(Interface::Hyperlink) {
            self.register_interface(
                &path,
                HyperlinkInterface::new(bus_name.clone(), node.clone()),
            )
            .await?;
        }
        if new_interfaces.contains(Interface::Image) {
            self.register_interface(&path, ImageInterface::new(node.clone()))
                .await?;
        }
        if new_interfaces.contains(Interface::Selection) {
            self.register_interface(
                &path,
                SelectionInterface::new(bus_name.clone(), node.clone()),
            )
            .await?;
        }
        if new_interfaces.contains(Interface::Text) {
            self.register_interface(&path, TextInterface::new(node.clone()))
                .await?;
        }
        if new_interfaces.contains(Interface::Value) {
            self.register_interface(&path, ValueInterface::new(node.clone()))
                .await?;
        }

        Ok(())
    }

    async fn register_interface<T>(&self, path: &str, interface: T) -> Result<bool>
    where
        T: zbus::object_server::Interface,
    {
        map_or_ignoring_recoverable_error(
            self.conn.object_server().at(path, interface).await,
            false,
            |result| result,
        )
    }

    pub(crate) async fn unregister_interfaces(
        &self,
        adapter_id: usize,
        node_id: FullNodeId,
        old_interfaces: InterfaceSet,
    ) -> zbus::Result<()> {
        let path = ObjectId::Node {
            adapter: adapter_id,
            node: node_id,
        }
        .path();
        if old_interfaces.contains(Interface::Accessible) {
            self.unregister_interface::<NodeAccessibleInterface>(&path)
                .await?;
        }
        if old_interfaces.contains(Interface::Action) {
            self.unregister_interface::<ActionInterface>(&path).await?;
        }
        if old_interfaces.contains(Interface::Component) {
            self.unregister_interface::<ComponentInterface>(&path)
                .await?;
        }
        if old_interfaces.contains(Interface::Document) {
            self.unregister_interface::<DocumentInterface>(&path)
                .await?;
        }
        if old_interfaces.contains(Interface::EditableText) {
            self.unregister_interface::<EditableTextInterface>(&path)
                .await?;
        }
        if old_interfaces.contains(Interface::Hyperlink) {
            self.unregister_interface::<HyperlinkInterface>(&path)
                .await?;
        }
        if old_interfaces.contains(Interface::Image) {
            self.unregister_interface::<ImageInterface>(&path).await?;
        }
        if old_interfaces.contains(Interface::Selection) {
            self.unregister_interface::<SelectionInterface>(&path)
                .await?;
        }
        if old_interfaces.contains(Interface::Text) {
            self.unregister_interface::<TextInterface>(&path).await?;
        }
        if old_interfaces.contains(Interface::Value) {
            self.unregister_interface::<ValueInterface>(&path).await?;
        }

        Ok(())
    }

    async fn unregister_interface<T>(&self, path: &str) -> Result<bool>
    where
        T: zbus::object_server::Interface,
    {
        map_or_ignoring_recoverable_error(
            self.conn.object_server().remove::<T, _>(path).await,
            false,
            |result| result,
        )
    }

    pub(crate) async fn emit_object_event(
        &self,
        adapter_id: usize,
        target: NodeIdOrRoot,
        event: ObjectEvent,
    ) -> Result<()> {
        let target = match target {
            NodeIdOrRoot::Node(node) => ObjectId::Node {
                adapter: adapter_id,
                node,
            },
            NodeIdOrRoot::Root => ObjectId::Root,
        };
        let interface = "org.a11y.atspi.Event.Object";
        let signal = match event {
            ObjectEvent::ActiveDescendantChanged(_) => "ActiveDescendantChanged",
            ObjectEvent::Announcement(_, _) => "Announcement",
            ObjectEvent::BoundsChanged(_) => "BoundsChanged",
            ObjectEvent::CaretMoved(_) => "TextCaretMoved",
            ObjectEvent::ChildAdded(_, _) | ObjectEvent::ChildRemoved(_) => "ChildrenChanged",
            ObjectEvent::PropertyChanged(_) => "PropertyChange",
            ObjectEvent::SelectionChanged => "SelectionChanged",
            ObjectEvent::StateChanged(_, _) => "StateChanged",
            ObjectEvent::TextInserted { .. } | ObjectEvent::TextRemoved { .. } => "TextChanged",
            ObjectEvent::TextSelectionChanged => "TextSelectionChanged",
        };
        match event {
            ObjectEvent::ActiveDescendantChanged(child) => {
                let child = ObjectId::Node {
                    adapter: adapter_id,
                    node: child,
                };
                let mut body = EventBodyBorrowed::default();
                body.any_data = child.to_address(self.unique_name().inner()).into();
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::Announcement(message, politeness) => {
                let mut body = EventBodyBorrowed::default();
                body.detail1 = politeness as i32;
                body.any_data = message.into();
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::BoundsChanged(bounds) => {
                let mut body = EventBodyBorrowed::default();
                body.any_data = Value::from(bounds);
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::CaretMoved(offset) => {
                let mut body = EventBodyBorrowed::default();
                body.detail1 = offset;
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::ChildAdded(index, child) => {
                let child = ObjectId::Node {
                    adapter: adapter_id,
                    node: child,
                };
                let mut body = EventBodyBorrowed::default();
                body.kind = "add";
                body.detail1 = index as i32;
                body.any_data = child.to_address(self.unique_name().inner()).into();
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::ChildRemoved(child) => {
                let child = ObjectId::Node {
                    adapter: adapter_id,
                    node: child,
                };
                let mut body = EventBodyBorrowed::default();
                body.kind = "remove";
                body.detail1 = -1;
                body.any_data = child.to_address(self.unique_name().inner()).into();
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::PropertyChanged(property) => {
                let mut body = EventBodyBorrowed::default();
                body.kind = match property {
                    Property::Name(_) => "accessible-name",
                    Property::Description(_) => "accessible-description",
                    Property::Parent(_) => "accessible-parent",
                    Property::Role(_) => "accessible-role",
                    Property::Value(_) => "accessible-value",
                };
                body.any_data = match property {
                    Property::Name(value) => Str::from(value).into(),
                    Property::Description(value) => Str::from(value).into(),
                    Property::Parent(parent) => {
                        let parent = match parent {
                            NodeIdOrRoot::Node(node) => ObjectId::Node {
                                adapter: adapter_id,
                                node,
                            },
                            NodeIdOrRoot::Root => ObjectId::Root,
                        };
                        parent.to_address(self.unique_name().inner()).into()
                    }
                    Property::Role(value) => Value::U32(value as u32),
                    Property::Value(value) => Value::F64(value),
                };
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::SelectionChanged => {
                self.emit_event(target, interface, signal, EventBodyBorrowed::default())
                    .await
            }
            ObjectEvent::StateChanged(state, value) => {
                let mut body = EventBodyBorrowed::default();
                body.kind = state.to_static_str();
                body.detail1 = value as i32;
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::TextInserted {
                start_index,
                length,
                content,
            } => {
                let mut body = EventBodyBorrowed::default();
                body.kind = "insert";
                body.detail1 = start_index;
                body.detail2 = length;
                body.any_data = content.into();
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::TextRemoved {
                start_index,
                length,
                content,
            } => {
                let mut body = EventBodyBorrowed::default();
                body.kind = "delete";
                body.detail1 = start_index;
                body.detail2 = length;
                body.any_data = content.into();
                self.emit_event(target, interface, signal, body).await
            }
            ObjectEvent::TextSelectionChanged => {
                self.emit_event(target, interface, signal, EventBodyBorrowed::default())
                    .await
            }
        }
    }

    pub(crate) async fn emit_window_event(
        &self,
        adapter_id: usize,
        target: FullNodeId,
        window_name: String,
        event: WindowEvent,
    ) -> Result<()> {
        let target = ObjectId::Node {
            adapter: adapter_id,
            node: target,
        };
        let signal = match event {
            WindowEvent::Activated => "Activate",
            WindowEvent::Deactivated => "Deactivate",
        };
        let mut body = EventBodyBorrowed::default();
        body.any_data = window_name.into();
        self.emit_event(target, "org.a11y.atspi.Event.Window", signal, body)
            .await
    }

    pub(crate) async fn emit_document_event(
        &self,
        adapter_id: usize,
        target: FullNodeId,
        event: DocumentEvent,
    ) -> Result<()> {
        let target = ObjectId::Node {
            adapter: adapter_id,
            node: target,
        };
        let signal = match event {
            DocumentEvent::LoadComplete => "LoadComplete",
        };
        self.emit_event(
            target,
            "org.a11y.atspi.Event.Document",
            signal,
            EventBodyBorrowed::default(),
        )
        .await
    }

    pub(crate) async fn emit_cache_add(&self, node: PlatformNode) -> Result<()> {
        let Ok(item) = cache_item_for_node(self.unique_name().inner(), &node) else {
            return Ok(());
        };
        self.emit_cache_signal("AddAccessible", &item).await
    }

    pub(crate) async fn emit_cache_remove(
        &self,
        adapter_id: usize,
        node_id: FullNodeId,
    ) -> Result<()> {
        let reference = object_ref(
            self.unique_name().inner(),
            ObjectId::Node {
                adapter: adapter_id,
                node: node_id,
            },
        );
        self.emit_cache_signal("RemoveAccessible", &reference).await
    }

    async fn emit_cache_signal<B>(&self, signal_name: &str, body: &B) -> Result<()>
    where
        B: serde::Serialize + zbus::zvariant::Type,
    {
        map_or_ignoring_recoverable_error(
            self.conn
                .emit_signal(
                    Option::<BusName>::None,
                    cache_path(),
                    InterfaceName::from_str_unchecked("org.a11y.atspi.Cache"),
                    MemberName::from_str_unchecked(signal_name),
                    &(body,),
                )
                .await,
            (),
            |_| (),
        )
    }

    async fn emit_event(
        &self,
        target: ObjectId,
        interface: &str,
        signal_name: &str,
        body: EventBodyBorrowed<'_>,
    ) -> Result<()> {
        map_or_ignoring_recoverable_error(
            self.conn
                .emit_signal(
                    Option::<BusName>::None,
                    target.path(),
                    InterfaceName::from_str_unchecked(interface),
                    MemberName::from_str_unchecked(signal_name),
                    &body,
                )
                .await,
            (),
            |_| (),
        )
    }
}

pub(crate) fn zbus_error_is_unrecoverable(error: &zbus::Error) -> bool {
    matches!(
        error,
        zbus::Error::InterfaceExists(..) | zbus::Error::MissingParameter(..)
    )
}

pub(crate) fn map_or_ignoring_recoverable_error<T, U, F>(
    result: zbus::Result<T>,
    default: U,
    f: F,
) -> zbus::Result<U>
where
    F: FnOnce(T) -> U,
{
    match result {
        Ok(result) => Ok(f(result)),
        Err(error) if zbus_error_is_unrecoverable(&error) => Err(error),
        Err(_) => Ok(default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atspi::{ObjectRef, Role, proxy::accessible::AccessibleProxy, proxy::cache::CacheProxy};
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
    };
    use zbus::{fdo, interface, zvariant::ObjectPath};

    use crate::util::block_on;

    struct PrivateBus(Child);

    impl PrivateBus {
        fn new() -> (Self, String) {
            let child = Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--nopidfile", "--print-address=1"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            let mut daemon = Self(child);
            let mut address = String::new();
            BufReader::new(daemon.0.stdout.take().unwrap())
                .read_line(&mut address)
                .unwrap();
            (daemon, address)
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    struct Registry;
    const DESKTOP_PATH: &str = "/org/a11y/atspi/accessible/desktop";

    #[interface(name = "org.a11y.atspi.Socket")]
    impl Registry {
        async fn embed(
            &self,
            plug: (&str, ObjectPath<'_>),
            #[zbus(connection)] connection: &Connection,
        ) -> fdo::Result<ObjectRefOwned> {
            // The registry can expose the application to clients before Embed returns.
            let accessible = AccessibleProxy::builder(connection)
                .destination(plug.0)?
                .path(plug.1)?
                .build()
                .await?;
            if accessible.get_role().await? != Role::Application {
                return Err(fdo::Error::Failed("unexpected_application_role".into()));
            }
            let desktop = ObjectRef::new_owned(
                connection.unique_name().unwrap().to_owned(),
                ObjectId::Root.path(),
            );
            if accessible.parent().await? != desktop {
                return Err(fdo::Error::Failed("unexpected_application_parent".into()));
            }
            Ok(ObjectRef::new_owned(
                connection.unique_name().unwrap().to_owned(),
                ObjectPath::from_static_str_unchecked(DESKTOP_PATH),
            ))
        }
    }

    #[test]
    fn application_root_is_queryable_during_registry_embedding() {
        let (_daemon, address) = PrivateBus::new();

        block_on(async {
            let executor = Executor::new();
            executor
                .run(async {
                    let registry = Builder::address(address.trim())
                        .unwrap()
                        .name("org.a11y.atspi.Registry")
                        .unwrap()
                        .serve_at(ObjectId::Root.path(), Registry)
                        .unwrap()
                        .build()
                        .await
                        .unwrap();
                    let bus = Bus::connect(address.trim().try_into().unwrap(), &executor)
                        .await
                        .unwrap();

                    let desktop = ObjectRef::new_owned(
                        registry.unique_name().unwrap().to_owned(),
                        ObjectPath::from_static_str_unchecked(DESKTOP_PATH),
                    );
                    let accessible = AccessibleProxy::builder(&registry)
                        .destination(bus.unique_name().as_str())
                        .unwrap()
                        .build()
                        .await
                        .unwrap();
                    assert_eq!(accessible.parent().await.unwrap(), desktop);
                    let cache = CacheProxy::builder(&registry)
                        .destination(bus.unique_name().as_str())
                        .unwrap()
                        .build()
                        .await
                        .unwrap();
                    let items = cache.get_items().await.unwrap();
                    assert_eq!(items[0].parent, desktop);
                })
                .await;
        });
    }

    #[cfg(not(feature = "tokio"))]
    #[test]
    fn first_call_queued_during_connection_setup_receives_a_reply() {
        use futures_lite::{StreamExt, future::poll_once};
        use std::{
            sync::mpsc,
            thread,
            time::{Duration, Instant},
        };

        let (_daemon, address) = PrivateBus::new();
        block_on(async {
            let registry = Builder::address(address.trim())
                .unwrap()
                .name("org.a11y.atspi.Registry")
                .unwrap()
                .serve_at(ObjectId::Root.path(), Registry)
                .unwrap()
                .build()
                .await
                .unwrap();
            let client = registry.clone();
            let (ready_tx, ready_rx) = mpsc::channel();
            let (sent_tx, sent_rx) = mpsc::channel();
            let probe = thread::spawn(move || {
                block_on(async {
                    let dbus = zbus::fdo::DBusProxy::new(&client).await.unwrap();
                    let mut names = dbus.receive_name_owner_changed().await.unwrap();
                    let mut replies = zbus::MessageStream::from(&client);
                    ready_tx.send(()).unwrap();
                    let deadline = Instant::now() + Duration::from_secs(5);
                    let target = loop {
                        if let Some(Some(signal)) = poll_once(names.next()).await {
                            let args = signal.args().unwrap();
                            if let BusName::Unique(name) = args.name() {
                                if args.new_owner().is_some() {
                                    break name.to_owned();
                                }
                            }
                        }
                        assert!(
                            Instant::now() < deadline,
                            "application_connection_not_observed"
                        );
                        thread::sleep(Duration::from_millis(1));
                    };
                    let call = zbus::Message::method_call(ObjectId::Root.path(), "Ping")
                        .unwrap()
                        .destination(target)
                        .unwrap()
                        .interface("org.freedesktop.DBus.Peer")
                        .unwrap()
                        .build(&())
                        .unwrap();
                    client.send(&call).await.unwrap();
                    sent_tx.send(()).unwrap();
                    let deadline = Instant::now() + Duration::from_secs(5);
                    loop {
                        if let Some(Some(reply)) = poll_once(replies.next()).await {
                            let reply = reply.unwrap();
                            if reply.header().reply_serial()
                                == Some(call.primary_header().serial_num())
                            {
                                return reply.message_type() == zbus::message::Type::MethodReturn;
                            }
                        }
                        if Instant::now() >= deadline {
                            return false;
                        }
                        thread::sleep(Duration::from_millis(1));
                    }
                })
            });
            ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();

            let executor = Executor::new();
            let mut connecting =
                Box::pin(Bus::connect(address.trim().try_into().unwrap(), &executor));
            let deadline = Instant::now() + Duration::from_secs(5);
            // Queue the first client call before driving the connection's worker.
            // A lazy dispatcher loses it when the already-queued reader runs first.
            while sent_rx.try_recv().is_err() {
                assert!(poll_once(connecting.as_mut()).await.is_none());
                assert!(Instant::now() < deadline, "early_call_not_sent");
                thread::sleep(Duration::from_millis(1));
            }
            executor
                .run(async {
                    let _bus = connecting.await.unwrap();
                    while !probe.is_finished() {
                        futures_lite::future::yield_now().await;
                    }
                    assert!(probe.join().unwrap(), "first_call_received_no_reply");
                })
                .await;
        });
    }

    #[test]
    fn cache_signals_preserve_their_single_structure_argument() {
        use futures_lite::{StreamExt, future::poll_once};
        use std::time::{Duration, Instant};

        let (_daemon, address) = PrivateBus::new();
        block_on(async {
            let executor = Executor::new();
            executor
                .run(async {
                    let registry = Builder::address(address.trim())
                        .unwrap()
                        .name("org.a11y.atspi.Registry")
                        .unwrap()
                        .serve_at(ObjectId::Root.path(), Registry)
                        .unwrap()
                        .build()
                        .await
                        .unwrap();
                    let bus = Bus::connect(address.trim().try_into().unwrap(), &executor)
                        .await
                        .unwrap();
                    let rule = zbus::MatchRule::builder()
                        .msg_type(zbus::message::Type::Signal)
                        .interface("org.a11y.atspi.Cache")
                        .unwrap()
                        .path(cache_path())
                        .unwrap()
                        .build();
                    let mut signals = zbus::MessageStream::for_match_rule(rule, &registry, Some(2))
                        .await
                        .unwrap();
                    let cache = CacheProxy::builder(&registry)
                        .destination(bus.unique_name().as_str())
                        .unwrap()
                        .build()
                        .await
                        .unwrap();
                    let item = cache.get_items().await.unwrap().remove(0);
                    bus.emit_cache_signal("AddAccessible", &item).await.unwrap();
                    bus.emit_cache_signal("RemoveAccessible", &item.object)
                        .await
                        .unwrap();
                    for member in ["AddAccessible", "RemoveAccessible"] {
                        let deadline = Instant::now() + Duration::from_secs(5);
                        let message = loop {
                            if let Some(Some(message)) = poll_once(signals.next()).await {
                                break message.unwrap();
                            }
                            assert!(Instant::now() < deadline, "cache signal missing");
                            futures_lite::future::yield_now().await;
                        };
                        assert_eq!(message.header().member().unwrap().as_str(), member);
                        // zbus normalizes a body's structure signature when reading it. Inspect
                        // the actual header bytes that libatspi consumes instead.
                        let data = message.data();
                        let raw = data.bytes();
                        let size = raw[12..16].try_into().unwrap();
                        let size = match raw[0] {
                            b'l' => u32::from_le_bytes(size),
                            b'B' => u32::from_be_bytes(size),
                            _ => panic!("unexpected D-Bus endianness"),
                        } as usize;
                        let expected = if member == "AddAccessible" {
                            "((so)(so)(so)iiassusau)"
                        } else {
                            "(so)"
                        };
                        let mut signature = vec![expected.len() as u8];
                        signature.extend_from_slice(expected.as_bytes());
                        signature.push(0);
                        assert!(
                            raw[16..16 + size]
                                .windows(signature.len())
                                .any(|s| s == signature),
                            "{member} has no single structure argument on the wire"
                        );
                        if member == "AddAccessible" {
                            let (received,): (atspi::CacheItem,) =
                                message.body().deserialize().unwrap();
                            assert_eq!(received, item);
                        } else {
                            let (received,): (ObjectRefOwned,) =
                                message.body().deserialize().unwrap();
                            assert_eq!(received, item.object);
                        }
                    }
                })
                .await;
        });
    }
}
