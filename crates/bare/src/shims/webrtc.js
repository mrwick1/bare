// WebRTC (W3C WebRTC 1.0, Media Capture and Streams). Made at the first read of one of its names, unless `BARE_WEBRTC=0`
// (`browser_shims.rs`). The source gives a function; the host calls it with `rtc(op, ...)`, the native side (`browser_webrtc.rs`).
// It gives the object of `navigator.mediaDevices`. The call thread of `bare-rtc` does ICE, DTLS, SCTP and RTP; this file keeps the
// state that the page sees: descriptions, transceivers, channels and the events.
(function () {
  "use strict";
  return function (rtc) {
    var P = new WeakMap(),
      PCS = {},
      MAKE = {};
    function st(o) {
      var s = P.get(o);
      if (!s) throw new TypeError("Illegal invocation");
      return s;
    }
    function uuid() {
      return crypto.randomUUID();
    }
    function err(name, text) {
      return new DOMException(text, name);
    }
    // An error text of the call thread starts with the DOMException name when it has one.
    function rtcErr(e) {
      var m = /^(\w+Error): (.*)$/.exec(e);
      return m ? err(m[1], m[2]) : err("OperationError", e);
    }
    function ev(type, fields, init) {
      var e = new Event(type, init);
      for (var k in fields)
        Object.defineProperty(e, k, {
          value: fields[k],
          enumerable: true,
          configurable: true,
        });
      return e;
    }
    function handlers(C, types) {
      types.forEach(function (t) {
        var k = "_on" + t;
        Object.defineProperty(C.prototype, "on" + t, {
          get: function () {
            return this[k] || null;
          },
          set: function (f) {
            if (this[k]) this.removeEventListener(t, this[k]);
            this[k] = typeof f === "function" ? f : null;
            if (this[k]) this.addEventListener(t, this[k]);
          },
          enumerable: true,
          configurable: true,
        });
      });
    }
    function tag(C, name) {
      Object.defineProperty(C.prototype, Symbol.toStringTag, {
        value: name,
        configurable: true,
      });
    }

    class RTCSessionDescription {
      constructor(init) {
        init = init || {};
        this.type = init.type === undefined ? "" : String(init.type);
        this.sdp =
          init.sdp === undefined || init.sdp === null ? "" : String(init.sdp);
      }
      toJSON() {
        return { type: this.type, sdp: this.sdp };
      }
    }
    class RTCIceCandidate {
      constructor(init) {
        init = init || {};
        if (init.sdpMid == null && init.sdpMLineIndex == null)
          throw new TypeError(
            "Failed to construct 'RTCIceCandidate': sdpMid and sdpMLineIndex are both null.",
          );
        var c = String(init.candidate || "");
        this.candidate = c;
        this.sdpMid = init.sdpMid == null ? null : String(init.sdpMid);
        this.sdpMLineIndex =
          init.sdpMLineIndex == null ? null : init.sdpMLineIndex | 0;
        this.usernameFragment =
          init.usernameFragment == null ? null : String(init.usernameFragment);
        var f = c.replace(/^candidate:/, "").split(" ");
        var ty = f.indexOf("typ");
        this.foundation = f[0] || null;
        this.component = f[1] === "1" ? "rtp" : f[1] === "2" ? "rtcp" : null;
        this.protocol = f[2] ? f[2].toLowerCase() : null;
        this.priority = f[3] ? +f[3] : null;
        this.address = f[4] || null;
        this.port = f[5] ? +f[5] : null;
        this.type = ty > 0 ? f[ty + 1] : null;
        this.tcpType = null;
        this.relatedAddress = null;
        this.relatedPort = null;
      }
      toJSON() {
        return {
          candidate: this.candidate,
          sdpMid: this.sdpMid,
          sdpMLineIndex: this.sdpMLineIndex,
          usernameFragment: this.usernameFragment,
        };
      }
    }

    class MediaStreamTrack extends EventTarget {
      constructor(k) {
        if (k !== MAKE) throw new TypeError("Illegal constructor");
        super();
      }
      get id() {
        return st(this).id;
      }
      get kind() {
        return st(this).kind;
      }
      get label() {
        return st(this).label;
      }
      get enabled() {
        return st(this).enabled;
      }
      set enabled(v) {
        st(this).enabled = !!v;
        if (st(this).cam || st(this).mic) mediaAll();
      }
      get muted() {
        return st(this).muted;
      }
      get readyState() {
        return st(this).state;
      }
      get contentHint() {
        return st(this).hint;
      }
      set contentHint(v) {
        st(this).hint = String(v);
      }
      stop() {
        st(this).state = "ended";
        if (st(this).cam || st(this).mic) mediaAll();
      }
      clone() {
        var s = st(this);
        return track(s.kind, s.label, s.remote, undefined, s.cam, s.mic);
      }
      getSettings() {
        var s = st(this);
        return s.kind === "audio"
          ? {
              deviceId: "default",
              groupId: "default",
              sampleRate: 48000,
              channelCount: 1,
              echoCancellation: true,
              noiseSuppression: true,
              autoGainControl: true,
            }
          : s.cam
            ? {
                deviceId: "camera",
                groupId: "camera",
                width: 640,
                height: 360,
                aspectRatio: 640 / 360,
                frameRate: 15,
                facingMode: "user",
                resizeMode: "none",
              }
            : {};
      }
      getConstraints() {
        return {};
      }
      getCapabilities() {
        return st(this).kind === "audio"
          ? {
              deviceId: "default",
              groupId: "default",
              channelCount: { min: 1, max: 2 },
              sampleRate: { min: 48000, max: 48000 },
              echoCancellation: [true, false],
              noiseSuppression: [true, false],
              autoGainControl: [true, false],
            }
          : {};
      }
      applyConstraints() {
        return Promise.resolve();
      }
    }
    handlers(MediaStreamTrack, ["mute", "unmute", "ended"]);
    function track(kind, label, remote, id, cam, mic) {
      var t = new MediaStreamTrack(MAKE);
      P.set(t, {
        cam: !!cam,
        mic: !!mic,
        id: id || uuid(),
        kind: kind,
        label: label,
        enabled: true,
        muted: !!remote,
        state: "live",
        hint: "",
        remote: !!remote,
      });
      return t;
    }

    class MediaStream extends EventTarget {
      constructor(arg) {
        super();
        var tracks =
          arg instanceof MediaStream
            ? st(arg).tracks.slice()
            : Array.isArray(arg)
              ? arg.slice()
              : [];
        P.set(this, { id: uuid(), tracks: tracks });
      }
      get id() {
        return st(this).id;
      }
      get active() {
        return st(this).tracks.some(function (t) {
          return t.readyState === "live";
        });
      }
      getTracks() {
        return st(this).tracks.slice();
      }
      getAudioTracks() {
        return st(this).tracks.filter(function (t) {
          return t.kind === "audio";
        });
      }
      getVideoTracks() {
        return st(this).tracks.filter(function (t) {
          return t.kind === "video";
        });
      }
      getTrackById(id) {
        return (
          st(this).tracks.find(function (t) {
            return t.id === id;
          }) || null
        );
      }
      addTrack(t) {
        var s = st(this);
        if (s.tracks.indexOf(t) < 0) s.tracks.push(t);
      }
      removeTrack(t) {
        var s = st(this),
          i = s.tracks.indexOf(t);
        if (i >= 0) s.tracks.splice(i, 1);
      }
      clone() {
        return new MediaStream(
          this.getTracks().map(function (t) {
            return t.clone();
          }),
        );
      }
    }
    handlers(MediaStream, ["addtrack", "removetrack"]);
    function stream(id) {
      var m = new MediaStream();
      if (id) st(m).id = id;
      return m;
    }

    var AUDIO = {
      codecs: [
        {
          mimeType: "audio/opus",
          clockRate: 48000,
          channels: 2,
          sdpFmtpLine: "minptime=10;useinbandfec=1",
        },
      ],
      headerExtensions: [],
    };
    function caps(kind) {
      return kind === "audio"
        ? JSON.parse(JSON.stringify(AUDIO))
        : kind === "video"
          ? {
              codecs: [
                {
                  mimeType: "video/H264",
                  clockRate: 90000,
                  sdpFmtpLine:
                    "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f",
                },
                { mimeType: "video/VP8", clockRate: 90000 },
              ],
              headerExtensions: [],
            }
          : null;
    }
    function stats() {
      return Promise.resolve(new RTCStatsReport());
    }
    class RTCStatsReport extends Map {}
    class RTCRtpSender {
      constructor() {
        throw new TypeError("Illegal constructor");
      }
      get track() {
        return st(this).track;
      }
      get transport() {
        return null;
      }
      get dtmf() {
        return null;
      }
      replaceTrack(t) {
        st(this).track = t || null;
        mediaSync(st(this).pc);
        return Promise.resolve();
      }
      getParameters() {
        var s = st(this);
        return {
          transactionId: uuid(),
          encodings: [{ active: true }],
          codecs: [],
          headerExtensions: [],
          rtcp: { cname: s.pc.cname, reducedSize: true },
        };
      }
      setParameters() {
        return Promise.resolve();
      }
      setStreams() {}
      getStats() {
        return stats();
      }
      static getCapabilities(kind) {
        return caps(kind);
      }
    }
    class RTCRtpReceiver {
      constructor() {
        throw new TypeError("Illegal constructor");
      }
      get track() {
        return st(this).track;
      }
      get transport() {
        return null;
      }
      get jitterBufferTarget() {
        return null;
      }
      set jitterBufferTarget(v) {}
      getParameters() {
        return { codecs: [], headerExtensions: [], rtcp: {} };
      }
      getContributingSources() {
        return [];
      }
      getSynchronizationSources() {
        return [];
      }
      getStats() {
        return stats();
      }
      static getCapabilities(kind) {
        return caps(kind);
      }
    }
    var DIRS = ["sendrecv", "sendonly", "recvonly", "inactive"];
    class RTCRtpTransceiver {
      constructor() {
        throw new TypeError("Illegal constructor");
      }
      get mid() {
        return st(this).mid;
      }
      get sender() {
        return st(this).sender;
      }
      get receiver() {
        return st(this).receiver;
      }
      get direction() {
        return st(this).dir;
      }
      set direction(v) {
        v = String(v);
        if (DIRS.indexOf(v) < 0)
          throw new TypeError(
            "The provided value '" +
              v +
              "' is not a valid enum value of type RTCRtpTransceiverDirection.",
          );
        var s = st(this);
        if (s.stopped)
          throw err("InvalidStateError", "The transceiver is stopped.");
        if (s.dir !== v) {
          s.dir = v;
          need(s.pc);
        }
      }
      get currentDirection() {
        return st(this).cur;
      }
      stop() {
        var s = st(this);
        s.stopped = true;
        s.dir = "stopped";
        s.cur = "stopped";
      }
      setCodecPreferences(codecs) {
        (codecs || []).forEach(function (c) {
          if (
            !/^audio\/(opus|red|telephone-event|cn)$/i.test(c.mimeType) &&
            !/^video\//i.test(c.mimeType) &&
            !/^audio\//i.test(c.mimeType)
          )
            throw err(
              "InvalidModificationError",
              "The codec is not supported.",
            );
        });
      }
    }
    function transceiver(pc, kind, dir, t, streams, remote) {
      var x = Object.create(RTCRtpTransceiver.prototype),
        snd = Object.create(RTCRtpSender.prototype),
        rcv = Object.create(RTCRtpReceiver.prototype);
      P.set(snd, { pc: pc, track: t || null, streams: streams || [] });
      P.set(rcv, { pc: pc, track: track(kind, "remote " + kind, true) });
      st(st(rcv).track).x = x;
      P.set(x, {
        pc: pc,
        kind: kind,
        mid: null,
        dir: dir,
        nat: dir,
        cur: null,
        sender: snd,
        receiver: rcv,
        stopped: false,
      });
      pc.xs.push(x);
      rtc(
        2,
        pc.id,
        kind,
        dir,
        (Math.random() * 0xffffffff) >>> 0,
        streams && streams[0] ? streams[0].id : "-",
        t ? t.id : uuid(),
        remote ? 1 : 0,
      );
      return x;
    }

    class RTCDataChannel extends EventTarget {
      constructor(k) {
        if (k !== MAKE) throw new TypeError("Illegal constructor");
        super();
      }
      get label() {
        return st(this).label;
      }
      get ordered() {
        return st(this).ordered;
      }
      get maxPacketLifeTime() {
        return st(this).life;
      }
      get maxRetransmits() {
        return st(this).rex;
      }
      get protocol() {
        return st(this).protocol;
      }
      get negotiated() {
        return st(this).negotiated;
      }
      get id() {
        return st(this).chan;
      }
      get readyState() {
        return st(this).state;
      }
      get bufferedAmount() {
        return 0;
      }
      get bufferedAmountLowThreshold() {
        return st(this).low;
      }
      set bufferedAmountLowThreshold(v) {
        st(this).low = v >>> 0;
      }
      get binaryType() {
        return st(this).bt;
      }
      set binaryType(v) {
        if (v === "blob" || v === "arraybuffer") st(this).bt = v;
      }
      send(data) {
        var s = st(this);
        if (s.state !== "open")
          throw err(
            "InvalidStateError",
            "Failed to execute 'send' on 'RTCDataChannel': RTCDataChannel.readyState is not 'open'",
          );
        if (data instanceof Blob) {
          var q = (s.q = (s.q || Promise.resolve())
            .then(function () {
              return data.arrayBuffer();
            })
            .then(function (b) {
              rtc(4, s.pc.id, s.chan, new Uint8Array(b));
            }));
          return void q;
        }
        var v = ArrayBuffer.isView(data)
          ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
          : data instanceof ArrayBuffer
            ? new Uint8Array(data)
            : String(data);
        if (s.q)
          s.q = s.q.then(function () {
            rtc(4, s.pc.id, s.chan, v);
          });
        else rtc(4, s.pc.id, s.chan, v);
      }
      close() {
        var s = st(this);
        if (s.state === "closing" || s.state === "closed") return;
        s.state = "closing";
        if (s.chan !== null) rtc(5, s.pc.id, s.chan);
      }
    }
    handlers(RTCDataChannel, [
      "open",
      "bufferedamountlow",
      "error",
      "closing",
      "close",
      "message",
    ]);
    function channel(pc, label, o) {
      var c = new RTCDataChannel(MAKE);
      P.set(c, {
        pc: pc,
        label: label,
        ordered: o.ordered !== false,
        life: o.maxPacketLifeTime == null ? null : o.maxPacketLifeTime,
        rex: o.maxRetransmits == null ? null : o.maxRetransmits,
        protocol: String(o.protocol || ""),
        negotiated: !!o.negotiated,
        chan: o.id == null ? null : o.id,
        state: "connecting",
        low: 0,
        bt: "arraybuffer",
        q: null,
      });
      return c;
    }

    // The `m=` sections of an SDP: `[{kind, mid, dir}]`.
    function sections(sdp) {
      return sdp
        .split(/\r?\nm=/)
        .slice(1)
        .map(function (b) {
          var mid = /\r?\na=mid:(\S+)/.exec(b),
            dir = /\r?\na=(sendrecv|sendonly|recvonly|inactive)/.exec(b);
          return {
            kind: b.split(" ")[0],
            mid: mid ? mid[1] : null,
            dir: dir ? dir[1] : "sendrecv",
            // Chrome reads `a=ssrc:N msid:` when the section has no `a=msid:` line (Teams sends only that form).
            msid: (
              /\r?\na=msid:(\S+) (\S+)/.exec(b) ||
              /\r?\na=ssrc:\d+ msid:(\S+) (\S+)/.exec(b) ||
              []
            ).slice(1),
          };
        });
    }
    var FLIP = {
      sendonly: "recvonly",
      recvonly: "sendonly",
      sendrecv: "sendrecv",
      inactive: "inactive",
    };
    // Give the transceivers the `mid` of their section, in order of kind. A remote offer makes a transceiver for a section that none has.
    function bind(s, sdp, remote) {
      sections(sdp).forEach(function (m) {
        if (m.kind !== "audio" && m.kind !== "video") return;
        var x =
          s.xs.find(function (x) {
            return st(x).mid === m.mid;
          }) ||
          s.xs.find(function (x) {
            var t = st(x);
            return t.mid === null && t.kind === m.kind && !t.stopped;
          });
        if (!x && remote)
          x = transceiver(s, m.kind, "recvonly", null, null, true);
        if (!x) return;
        var t = st(x);
        t.mid = m.mid;
        if (remote) t.remoteDir = FLIP[m.dir];
        else t.cur = s.remote ? m.dir : null;
        // The far side sends on this section: the page gets its track now, as a browser gives it at the remote description.
        if (
          remote &&
          !t.fired &&
          (m.dir === "sendrecv" || m.dir === "sendonly")
        ) {
          t.fired = true;
          var ids = m.msid[0] && m.msid[0] !== "-" ? [m.msid[0]] : [];
          setTimeout(function () {
            on(s.self, s, 3, 0, m.mid, ids.join(" "));
          }, 0);
        }
      });
    }
    // The local description that the page sees: its own text, with the candidates gathered so far in their sections.
    function withCandidates(s) {
      if (!s.local) return null;
      var parts = s.local.sdp.split(/(?=\r?\nm=)/);
      s.cands.forEach(function (c) {
        var i = c[1] + 1,
          line = "\r\na=" + c[0];
        if (parts[i] && parts[i].indexOf(line) < 0)
          parts[i] = parts[i].replace(/\r?\n?$/, "") + line + "\r\n";
      });
      if (s.gather === "complete") {
        for (var i = 1; i < parts.length; i++)
          if (parts[i].indexOf("a=end-of-candidates") < 0)
            parts[i] =
              parts[i].replace(/\r?\n?$/, "") + "\r\na=end-of-candidates\r\n";
      }
      return new RTCSessionDescription({
        type: s.local.type,
        sdp: parts.join(""),
      });
    }
    function setState(o, s, key, v, type) {
      if (s[key] === v || s.closed) return;
      s[key] = v;
      o.dispatchEvent(new Event(type));
    }
    // `negotiationneeded` once, in a task, when the connection is stable.
    function need(s) {
      if (s.needQueued || s.closed) return;
      s.needQueued = true;
      setTimeout(function () {
        s.needQueued = false;
        if (!s.closed && s.signaling === "stable")
          s.self.dispatchEvent(new Event("negotiationneeded"));
      }, 0);
    }
    // Give the call thread each direction that changed since the last offer or answer (`direction`, `addTrack`, `removeTrack`).
    function sync(s) {
      s.xs.forEach(function (x, i) {
        var q = st(x);
        if (q.dir !== q.nat && !q.stopped) {
          q.nat = q.dir;
          rtc(8, s.id, i, q.dir);
        }
      });
      mediaSync(s);
    }
    // Tell the call thread which senders carry live, enabled device tracks.
    function mediaSync(s) {
      if (s.closed) return;
      var microphone = -1;
      s.xs.forEach(function (x, i) {
        var q = st(x),
          t = st(q.sender).track,
          active =
            !!t &&
            !q.stopped &&
            t.readyState === "live" &&
            t.enabled &&
            (q.dir === "sendrecv" || q.dir === "sendonly"),
          camera = active && st(t).cam;
        if (camera !== !!q.cam) {
          q.cam = camera;
          rtc(9, s.id, i, camera ? 1 : 0);
        }
        if (active && st(t).mic && microphone === -1) microphone = i;
      });
      if (s.microphone !== microphone) {
        s.microphone = microphone;
        rtc(13, s.id, microphone);
      }
    }
    function mediaAll() {
      for (var k in PCS) mediaSync(PCS[k]);
    }
    function ask(s, op, a, b, c) {
      return new Promise(function (resolve, reject) {
        if (s.closed)
          return reject(
            err("InvalidStateError", "The RTCPeerConnection is closed."),
          );
        var req = s.req++;
        s.wait[req] = [resolve, reject];
        rtc(
          1,
          s.id,
          req,
          op,
          a === undefined ? "" : a,
          b === undefined ? "" : b,
          c === undefined ? -1 : c,
        );
      });
    }
    // Run the operations of a connection one at a time, as the spec's operations chain does.
    function chain(s, f) {
      var p = s.ops.then(f);
      s.ops = p.catch(function () {});
      return p;
    }
    // Candidates come before the page set its local description: they wait for it.
    function flushCands(o, s) {
      if (!s.local || s.closed) return;
      var q = s.pend;
      s.pend = [];
      q.forEach(function (c) {
        if (c === null) {
          setState(o, s, "gather", "complete", "icegatheringstatechange");
          o.dispatchEvent(ev("icecandidate", { candidate: null, url: null }));
          return;
        }
        setState(o, s, "gather", "gathering", "icegatheringstatechange");
        s.cands.push(c);
        o.dispatchEvent(
          ev("icecandidate", {
            candidate: new RTCIceCandidate({
              candidate: c[0],
              sdpMid: c[2],
              sdpMLineIndex: c[1],
            }),
            url: null,
          }),
        );
      });
    }
    function legacy(p, ok, fail) {
      if (typeof ok !== "function") return p;
      return p
        .then(ok, typeof fail === "function" ? fail : undefined)
        .then(function () {});
    }

    class RTCSctpTransport extends EventTarget {
      constructor(k) {
        if (k !== MAKE) throw new TypeError("Illegal constructor");
        super();
        P.set(this, { state: "connecting", size: 0, channels: null });
      }
      get state() { return st(this).state; }
      get maxMessageSize() { return st(this).size; }
      get maxChannels() { return st(this).channels; }
    }
    handlers(RTCSctpTransport, ["statechange"]);

    class RTCPeerConnection extends EventTarget {
      constructor(config) {
        super();
        config = config || {};
        var servers = config.iceServers || [];
        var lines = [config.iceTransportPolicy === "relay" ? "relay" : "all"];
        servers.forEach(function (sv) {
          var urls =
            typeof sv.urls === "string"
              ? [sv.urls]
              : Array.from(sv.urls || sv.url || [], String);
          urls.forEach(function (u) {
            if (!/^(stuns?|turns?):/.test(u))
              throw err(
                "SyntaxError",
                "Failed to construct 'RTCPeerConnection': '" +
                  u +
                  "' is not a valid URL.",
              );
          });
          lines.push(
            urls.join(" ") +
              "\t" +
              (sv.username || "") +
              "\t" +
              (sv.credential || ""),
          );
        });
        var o = this;
        var s = {
          self: o,
          id: -1,
          config: Object.assign(
            {
              iceServers: [],
              iceTransportPolicy: "all",
              bundlePolicy: "balanced",
              rtcpMuxPolicy: "require",
              iceCandidatePoolSize: 0,
              certificates: [],
            },
            config,
          ),
          signaling: "stable",
          gather: "new",
          ice: "new",
          conn: "new",
          closed: false,
          local: null,
          remote: null,
          pendLocal: null,
          pendRemote: null,
          curLocal: null,
          curRemote: null,
          xs: [],
          chans: {},
          mine: {},
          req: 0,
          wait: {},
          ops: Promise.resolve(),
          pend: [],
          cands: [],
          needQueued: false,
          dcs: 0,
          cname: uuid(),
          microphone: -1,
        };
        P.set(this, s);
        s.id = rtc(0, lines.join("\n"), function (kind, a, b, c, d, e) {
          on(o, s, kind, a, b, c, d, e);
        });
        PCS[s.id] = s;
      }
      get localDescription() {
        return withCandidates(st(this));
      }
      get currentLocalDescription() {
        var s = st(this);
        return s.signaling === "stable" ? withCandidates(s) : null;
      }
      get pendingLocalDescription() {
        var s = st(this);
        return s.signaling === "stable" ? null : withCandidates(s);
      }
      get remoteDescription() {
        var s = st(this);
        return s.remote ? new RTCSessionDescription(s.remote) : null;
      }
      get currentRemoteDescription() {
        var s = st(this);
        return s.remote && s.signaling === "stable"
          ? new RTCSessionDescription(s.remote)
          : null;
      }
      get pendingRemoteDescription() {
        var s = st(this);
        return s.remote && s.signaling !== "stable"
          ? new RTCSessionDescription(s.remote)
          : null;
      }
      get signalingState() {
        return st(this).signaling;
      }
      get iceGatheringState() {
        return st(this).gather;
      }
      get iceConnectionState() {
        return st(this).ice;
      }
      get connectionState() {
        return st(this).conn;
      }
      get canTrickleIceCandidates() {
        return st(this).remote ? true : null;
      }
      get sctp() {
        var s = st(this), application = /^m=application [1-9]\d* .*SCTP/m;
        if (s.sctp) return s.sctp;
        if (application.test(s.local?.sdp || "") || application.test(s.remote?.sdp || ""))
          return s.pendingSctp || (s.pendingSctp = new RTCSctpTransport(MAKE));
        s.pendingSctp = null;
        return null;
      }
      getConfiguration() {
        return Object.assign({}, st(this).config);
      }
      setConfiguration(c) {
        var s = st(this);
        if (s.closed)
          throw err("InvalidStateError", "The RTCPeerConnection is closed.");
        Object.assign(s.config, c || {});
      }
      createOffer(a, b, c) {
        var s = st(this),
          opts = typeof a === "function" ? c : a;
        var p = chain(s, function () {
          opts &&
            opts.offerToReceiveAudio &&
            !s.xs.some(function (x) {
              return st(x).kind === "audio";
            }) &&
            transceiver(s, "audio", "recvonly");
          sync(s);
          return ask(s, 0, opts && opts.iceRestart ? "true" : "").then(
            function (r) {
              return new RTCSessionDescription({ type: r[0], sdp: r[1] });
            },
          );
        });
        return legacy(p, a, b);
      }
      createAnswer(a, b) {
        var s = st(this);
        return legacy(
          chain(s, function () {
            sync(s);
            return ask(s, 1).then(function (r) {
              return new RTCSessionDescription({ type: r[0], sdp: r[1] });
            });
          }),
          a,
          b,
        );
      }
      setLocalDescription(desc, a, b) {
        var s = st(this),
          o = this;
        var p = chain(s, function () {
          var type =
            desc && desc.type
              ? String(desc.type)
              : s.signaling === "have-remote-offer" ||
                  s.signaling === "have-local-pranswer"
                ? "answer"
                : "offer";
          var sdp = desc && desc.sdp ? String(desc.sdp) : "";
          var made = sdp
            ? Promise.resolve([type, sdp])
            : type === "rollback"
              ? Promise.resolve(["rollback", ""])
              : ask(s, type === "offer" ? 0 : 1);
          return made
            .then(function (r) {
              // An empty SDP is the last one made: the call thread keeps it.
              return ask(s, 2, r[0], sdp ? r[1] : "").then(function () {
                return r[1] || "";
              });
            })
            .then(function (text) {
              if (type === "rollback") {
                s.local = s.curLocal;
                setState(o, s, "signaling", "stable", "signalingstatechange");
                return;
              }
              if (!text && sdp === "") text = s.lastMade || "";
              s.local = { type: type, sdp: text };
              bind(s, text, false);
              if (type === "answer") {
                s.curLocal = s.local;
                s.curRemote = s.remote;
              }
              setState(
                o,
                s,
                "signaling",
                type === "offer"
                  ? "have-local-offer"
                  : type === "pranswer"
                    ? "have-local-pranswer"
                    : "stable",
                "signalingstatechange",
              );
              setTimeout(function () {
                flushCands(o, s);
              }, 0);
            });
        });
        return legacy(p, a, b);
      }
      setRemoteDescription(desc, a, b) {
        var s = st(this),
          o = this;
        var p = chain(s, function () {
          if (!desc || !desc.type)
            return Promise.reject(
              new TypeError(
                "Failed to execute 'setRemoteDescription' on 'RTCPeerConnection': The provided value is not a valid description.",
              ),
            );
          var type = String(desc.type),
            sdp = String(desc.sdp || "");
          return ask(s, 3, type, sdp).then(function () {
            if (type === "rollback") {
              s.remote = s.curRemote;
              setState(o, s, "signaling", "stable", "signalingstatechange");
              return;
            }
            s.remote = { type: type, sdp: sdp };
            bind(s, sdp, true);
            if (type === "answer") {
              s.curLocal = s.local;
              s.curRemote = s.remote;
            }
            s.xs.forEach(function (x) {
              var t = st(x);
              if (t.mid !== null && s.local && type === "answer")
                t.cur = t.remoteDir || t.dir;
            });
            setState(
              o,
              s,
              "signaling",
              type === "offer"
                ? "have-remote-offer"
                : type === "pranswer"
                  ? "have-remote-pranswer"
                  : "stable",
              "signalingstatechange",
            );
          });
        });
        return legacy(p, a, b);
      }
      addIceCandidate(c, a, b) {
        var s = st(this);
        var p = chain(s, function () {
          if (!s.remote)
            return Promise.reject(
              err(
                "InvalidStateError",
                "Failed to execute 'addIceCandidate' on 'RTCPeerConnection': The remote description was null",
              ),
            );
          if (!c || !c.candidate) return;
          var idx = c.sdpMLineIndex == null ? -1 : c.sdpMLineIndex;
          return ask(
            s,
            4,
            String(c.candidate),
            c.sdpMid == null ? "" : String(c.sdpMid),
            idx,
          ).then(function () {});
        });
        return legacy(p, a, b);
      }
      restartIce() {
        need(st(this));
      }
      getSenders() {
        return st(this)
          .xs.filter(function (x) {
            return !st(x).stopped;
          })
          .map(function (x) {
            return st(x).sender;
          });
      }
      getReceivers() {
        return st(this)
          .xs.filter(function (x) {
            return !st(x).stopped;
          })
          .map(function (x) {
            return st(x).receiver;
          });
      }
      getTransceivers() {
        return st(this).xs.slice();
      }
      addTrack(t) {
        var s = st(this);
        if (s.closed)
          throw err("InvalidStateError", "The RTCPeerConnection is closed.");
        if (!(t instanceof MediaStreamTrack))
          throw new TypeError(
            "Failed to execute 'addTrack' on 'RTCPeerConnection': parameter 1 is not of type 'MediaStreamTrack'.",
          );
        if (
          this.getSenders().some(function (x) {
            return x.track === t;
          })
        )
          throw err(
            "InvalidAccessError",
            "A sender already exists for the track.",
          );
        var free = s.xs.find(function (x) {
          var q = st(x);
          return (
            q.kind === t.kind &&
            !q.stopped &&
            !st(q.sender).track &&
            q.mid !== null
          );
        });
        if (free) {
          var q = st(free);
          st(q.sender).track = t;
          if (q.dir === "recvonly") q.dir = "sendrecv";
          if (q.dir === "inactive") q.dir = "sendonly";
          need(s);
          return q.sender;
        }
        var x = transceiver(
          s,
          t.kind,
          "sendrecv",
          t,
          Array.prototype.slice.call(arguments, 1),
        );
        need(s);
        return st(x).sender;
      }
      // Legacy, as in Chrome: one sender for each track of the stream that has none.
      addStream(m) {
        var self = this,
          have = this.getSenders().map(function (x) {
            return x.track;
          });
        m.getTracks().forEach(function (t) {
          if (have.indexOf(t) < 0) self.addTrack(t, m);
        });
      }
      removeTrack(sender) {
        var x = st(this).xs.find(function (x) {
          return st(x).sender === sender;
        });
        if (!x) return;
        var q = st(x);
        st(sender).track = null;
        q.dir =
          q.dir === "sendrecv"
            ? "recvonly"
            : q.dir === "sendonly"
              ? "inactive"
              : q.dir;
        mediaSync(st(this));
        need(st(this));
      }
      addTransceiver(what, init) {
        var s = st(this);
        if (s.closed)
          throw err("InvalidStateError", "The RTCPeerConnection is closed.");
        var kind = typeof what === "string" ? what : what && what.kind;
        if (kind !== "audio" && kind !== "video")
          throw new TypeError(
            "Failed to execute 'addTransceiver' on 'RTCPeerConnection': The provided value '" +
              kind +
              "' is not a valid enum value of type MediaStreamTrackKind.",
          );
        var dir = init && init.direction ? String(init.direction) : "sendrecv";
        if (DIRS.indexOf(dir) < 0)
          throw new TypeError(
            "The provided value '" +
              dir +
              "' is not a valid enum value of type RTCRtpTransceiverDirection.",
          );
        var x = transceiver(
          s,
          kind,
          dir,
          typeof what === "string" ? null : what,
          init && init.streams,
        );
        need(s);
        return x;
      }
      createDataChannel(label, o) {
        var s = st(this);
        if (s.closed)
          throw err("InvalidStateError", "The RTCPeerConnection is closed.");
        o = o || {};
        if (o.maxPacketLifeTime != null && o.maxRetransmits != null)
          throw new TypeError(
            "Failed to execute 'createDataChannel' on 'RTCPeerConnection': Cannot set both maxPacketLifeTime and maxRetransmits.",
          );
        if (o.negotiated && o.id == null)
          throw new TypeError(
            "Failed to execute 'createDataChannel' on 'RTCPeerConnection': RTCDataChannelInit.negotiated is true, but RTCDataChannelInit.id is null.",
          );
        var c = channel(s, String(label === undefined ? "" : label), o),
          n = s.dcs++;
        s.mine[n] = c;
        rtc(
          3,
          s.id,
          n,
          st(c).label,
          o.ordered === false ? 0 : 1,
          o.maxRetransmits == null ? -1 : o.maxRetransmits,
          o.maxPacketLifeTime == null ? -1 : o.maxPacketLifeTime,
          st(c).protocol,
          o.negotiated ? o.id : -1,
        );
        if (n === 0) need(s);
        return c;
      }
      getStats() {
        var s = st(this);
        if (s.closed) return stats();
        return ask(s, 5).then(function (entries) {
          var report = new RTCStatsReport(),
            timestamp = performance.now();
          entries.forEach(function (entry) {
            entry.timestamp = timestamp;
            report.set(entry.id, entry);
          });
          return report;
        });
      }
      close() {
        var s = st(this);
        if (s.closed) return;
        s.signaling = "closed";
        s.ice = "closed";
        s.conn = "closed";
        s.closed = true;
        if (this.sctp) st(this.sctp).state = "closed";
        rtc(6, s.id);
        delete PCS[s.id];
        for (var k in s.chans) {
          var c = st(s.chans[k]);
          c.state = "closed";
        }
        s.xs.forEach(function (x) {
          var q = st(x);
          q.stopped = true;
          q.cur = "stopped";
          st(q.receiver.track).state = "ended";
        });
        for (var r in s.wait)
          s.wait[r][1](
            err("InvalidStateError", "The RTCPeerConnection is closed."),
          );
        s.wait = {};
      }
      static generateCertificate() {
        return Promise.resolve({
          expires: Date.now() + 2592000000,
          getFingerprints: function () {
            return [];
          },
        });
      }
    }
    handlers(RTCPeerConnection, [
      "negotiationneeded",
      "icecandidate",
      "icecandidateerror",
      "signalingstatechange",
      "iceconnectionstatechange",
      "icegatheringstatechange",
      "connectionstatechange",
      "track",
      "addstream",
      "datachannel",
    ]);

    // Events of the call thread for one connection (see `browser_webrtc.rs`).
    function on(o, s, kind, a, b, c, d, e) {
      if (s.closed) return;
      if (kind === 0) {
        var w = s.wait[a];
        delete s.wait[a];
        if (!w) return;
        if (b !== null) w[1](rtcErr(b));
        else if (c === "stats") w[0](d);
        else {
          if (d) s.lastMade = d;
          w[0]([c, d]);
        }
      } else if (kind === 1) {
        s.pend.push(a === null ? null : [a, c < 0 ? 0 : c, b || null]);
        flushCands(o, s);
      } else if (kind === 2) {
        if (a === "gathering" && b === "complete") {
          s.pend.push(null);
          flushCands(o, s);
        } else if (a === "ice")
          setState(o, s, "ice", b, "iceconnectionstatechange");
        else if (a === "connection") {
          setState(o, s, "conn", b, "connectionstatechange");
          if (b === "connected")
            s.xs.forEach(function (x) {
              var t = st(st(x).receiver.track);
              if (t.muted) {
                t.muted = false;
              }
            });
        }
      } else if (kind === 3) {
        var x = s.xs.find(function (x) {
          return st(x).mid === b;
        });
        if (!x || (a !== 0 && st(x).fired)) return;
        st(x).fired = true;
        var t = st(x).receiver.track;
        var ids = c ? c.split(" ") : [];
        var fresh = [];
        var streams = ids.map(function (id) {
          var m = (s.streams = s.streams || {})[id];
          if (!m) fresh.push((m = s.streams[id] = stream(id)));
          m.addTrack(t);
          return m;
        });
        o.dispatchEvent(
          ev("track", {
            track: t,
            streams: Object.freeze(streams),
            receiver: st(x).receiver,
            transceiver: x,
          }),
        );
        fresh.forEach(function (m) {
          o.dispatchEvent(ev("addstream", { stream: m }));
        });
      } else if (kind === 4) {
        var dc =
          a >= 0 ? s.mine[a] : channel(s, c, { ordered: e, protocol: d });
        if (!dc) return;
        st(dc).chan = b;
        s.chans[b] = dc;
        if (a < 0) o.dispatchEvent(ev("datachannel", { channel: dc }));
      } else if (kind === 5 || kind === 7) {
        var ch = s.chans[a];
        if (!ch) return;
        var cs = st(ch);
        if (kind === 5) {
          cs.state = "open";
          ch.dispatchEvent(new Event("open"));
        } else if (cs.state !== "closed") {
          cs.state = "closed";
          ch.dispatchEvent(new Event("close"));
        }
      } else if (kind === 6) {
        var ch2 = s.chans[a];
        if (!ch2) return;
        var data =
          typeof b === "string" || st(ch2).bt === "arraybuffer"
            ? b
            : new Blob([b]);
        ch2.dispatchEvent(
          ev("message", {
            data: data,
            origin: location.origin,
            lastEventId: "",
            source: null,
            ports: Object.freeze([]),
          }),
        );
      } else if (kind === 9) {
        var t = s.sctp || (s.sctp = s.pendingSctp || new RTCSctpTransport(MAKE)),
          q = st(t);
        q.size = b === null ? 0 : b;
        q.channels = c;
        setState(t, q, "state", a, "statechange");
      } else if (kind === 8) {
        console.error("RTCPeerConnection: " + a);
      }
    }

    // Web Audio: the graph that a call page builds. A node records its links and plays no sound. The call thread sends the
    // microphone itself, so the track of a `MediaStreamAudioDestinationNode` is a microphone track. An `AnalyserNode` reads
    // silence. `AudioWorklet` has no processors yet.
    class BaseAudioContext extends EventTarget {
      constructor(k, o) {
        if (k !== MAKE) throw new TypeError("Illegal constructor");
        super();
        o = o || {};
        var rate = o.sampleRate === undefined ? 48000 : Number(o.sampleRate);
        if (!(rate >= 3000 && rate <= 768000))
          throw err("NotSupportedError", "The sample rate is not supported");
        P.set(this, {
          rate: rate,
          state: "running",
          t0: performance.now(),
          sink: "",
        });
        st(this).dest = node(AudioDestinationNode, this, 1, 0, {
          maxChannelCount: 2,
        });
        st(this).worklet = new AudioWorklet(MAKE);
      }
      get sampleRate() {
        return st(this).rate;
      }
      get state() {
        return st(this).state;
      }
      get currentTime() {
        var s = st(this);
        if (s.state !== "running") return s.frozen || 0;
        var q = 128 / s.rate;
        return Math.floor((performance.now() - s.t0) / 1000 / q) * q;
      }
      get destination() {
        return st(this).dest;
      }
      get audioWorklet() {
        return st(this).worklet;
      }
      get listener() {
        return null;
      }
      createGain() {
        var n = node(GainNode, this, 1, 1);
        st(n).gain = param(1);
        return n;
      }
      createAnalyser() {
        var n = node(AnalyserNode, this, 1, 1);
        Object.assign(st(n), { fft: 2048, smooth: 0.8, min: -100, max: -30 });
        return n;
      }
      createBuffer(channels, length, rate) {
        return new AudioBuffer({
          numberOfChannels: channels,
          length: length,
          sampleRate: rate,
        });
      }
      createBufferSource() {
        var n = node(AudioBufferSourceNode, this, 0, 1);
        Object.assign(st(n), {
          buffer: null,
          loop: false,
          playbackRate: param(1),
        });
        return n;
      }
      decodeAudioData(data, ok, fail) {
        var e = err("EncodingError", "Unable to decode audio data");
        if (typeof fail === "function") setTimeout(fail, 0, e);
        return Promise.reject(e);
      }
    }
    handlers(BaseAudioContext, ["statechange"]);
    function setCtx(c, state) {
      var s = st(c);
      if (s.state === state || s.state === "closed") return Promise.resolve();
      if (state !== "running") s.frozen = c.currentTime;
      else s.t0 = performance.now() - (s.frozen || 0) * 1000;
      s.state = state;
      setTimeout(function () {
        c.dispatchEvent(new Event("statechange"));
      }, 0);
      return Promise.resolve();
    }
    class AudioContext extends BaseAudioContext {
      constructor(o) {
        super(MAKE, o);
      }
      get baseLatency() {
        return 128 / st(this).rate;
      }
      get outputLatency() {
        return 0.02;
      }
      get sinkId() {
        return st(this).sink;
      }
      resume() {
        return setCtx(this, "running");
      }
      suspend() {
        return setCtx(this, "suspended");
      }
      close() {
        return setCtx(this, "closed");
      }
      setSinkId(id) {
        st(this).sink = typeof id === "string" ? id : "";
        return Promise.resolve();
      }
      createMediaStreamSource(stream) {
        if (!(stream instanceof MediaStream) || !stream.getAudioTracks().length)
          throw err("InvalidStateError", "The stream has no audio track");
        var n = node(MediaStreamAudioSourceNode, this, 0, 1);
        st(n).stream = stream;
        return n;
      }
      createMediaStreamDestination() {
        var n = node(MediaStreamAudioDestinationNode, this, 1, 0);
        st(n).stream = new MediaStream([
          track("audio", "MediaStreamAudioDestinationNode", false, undefined, false, true),
        ]);
        return n;
      }
    }
    function param(v) {
      var p = new AudioParam(MAKE);
      P.set(p, { v: v, d: v });
      return p;
    }
    class AudioParam {
      constructor(k) {
        if (k !== MAKE) throw new TypeError("Illegal constructor");
      }
      get value() {
        return st(this).v;
      }
      set value(v) {
        st(this).v = Number(v);
      }
      get defaultValue() {
        return st(this).d;
      }
      setValueAtTime(v) {
        st(this).v = Number(v);
        return this;
      }
      linearRampToValueAtTime(v) {
        return this.setValueAtTime(v);
      }
      exponentialRampToValueAtTime(v) {
        return this.setValueAtTime(v);
      }
      setTargetAtTime(v) {
        return this.setValueAtTime(v);
      }
      cancelScheduledValues() {
        return this;
      }
    }
    function node(C, ctx, ins, outs, more) {
      var n = Reflect.construct(AudioNode, [MAKE], C);
      P.set(
        n,
        Object.assign(
          { ctx: ctx, ins: ins, outs: outs, to: [], channels: 2 },
          more,
        ),
      );
      return n;
    }
    class AudioNode extends EventTarget {
      constructor(k) {
        if (k !== MAKE) throw new TypeError("Illegal constructor");
        super();
      }
      get context() {
        return st(this).ctx;
      }
      get numberOfInputs() {
        return st(this).ins;
      }
      get numberOfOutputs() {
        return st(this).outs;
      }
      get channelCount() {
        return st(this).channels;
      }
      set channelCount(v) {
        st(this).channels = v >>> 0;
      }
      connect(to, out, input) {
        var s = st(this);
        if (to instanceof AudioParam) return undefined;
        if (!(to instanceof AudioNode))
          throw new TypeError("The target is not an AudioNode");
        if (st(to).ctx !== s.ctx)
          throw err(
            "InvalidAccessError",
            "The nodes are in different contexts",
          );
        if ((out || 0) >= s.outs || (input || 0) >= st(to).ins)
          throw err(
            "IndexSizeError",
            "The output or input index is out of range",
          );
        if (s.to.indexOf(to) < 0) s.to.push(to);
        return to;
      }
      disconnect(to) {
        var s = st(this);
        s.to =
          to === undefined
            ? []
            : s.to.filter(function (x) {
                return x !== to;
              });
      }
    }
    class AudioDestinationNode extends AudioNode {
      get maxChannelCount() {
        return st(this).maxChannelCount;
      }
    }
    class GainNode extends AudioNode {
      constructor(ctx, o) {
        if (!(ctx instanceof BaseAudioContext))
          throw new TypeError("The context is not an AudioContext");
        var n = ctx.createGain();
        if (o && o.gain !== undefined) n.gain.value = o.gain;
        return n;
      }
      get gain() {
        return st(this).gain;
      }
    }
    class AnalyserNode extends AudioNode {
      constructor(ctx) {
        if (!(ctx instanceof BaseAudioContext))
          throw new TypeError("The context is not an AudioContext");
        return ctx.createAnalyser();
      }
      get fftSize() {
        return st(this).fft;
      }
      set fftSize(v) {
        if (v < 32 || v > 32768 || v & (v - 1))
          throw err(
            "IndexSizeError",
            "The FFT size must be a power of two from 32 to 32768",
          );
        st(this).fft = v;
      }
      get frequencyBinCount() {
        return st(this).fft / 2;
      }
      get smoothingTimeConstant() {
        return st(this).smooth;
      }
      set smoothingTimeConstant(v) {
        st(this).smooth = Number(v);
      }
      get minDecibels() {
        return st(this).min;
      }
      set minDecibels(v) {
        st(this).min = Number(v);
      }
      get maxDecibels() {
        return st(this).max;
      }
      set maxDecibels(v) {
        st(this).max = Number(v);
      }
      getFloatTimeDomainData(a) {
        a.fill(0);
      }
      getByteTimeDomainData(a) {
        a.fill(128);
      }
      getFloatFrequencyData(a) {
        a.fill(-Infinity);
      }
      getByteFrequencyData(a) {
        a.fill(0);
      }
    }
    class AudioBufferSourceNode extends AudioNode {
      get buffer() {
        return st(this).buffer;
      }
      set buffer(b) {
        st(this).buffer = b;
      }
      get loop() {
        return st(this).loop;
      }
      set loop(v) {
        st(this).loop = !!v;
      }
      get playbackRate() {
        return st(this).playbackRate;
      }
      start() {
        var n = this,
          b = st(this).buffer;
        if (!st(this).loop)
          setTimeout(
            function () {
              n.dispatchEvent(new Event("ended"));
            },
            b ? b.duration * 1000 : 0,
          );
      }
      stop() {}
    }
    handlers(AudioBufferSourceNode, ["ended"]);
    class MediaStreamAudioSourceNode extends AudioNode {
      get mediaStream() {
        return st(this).stream;
      }
    }
    class MediaStreamAudioDestinationNode extends AudioNode {
      get stream() {
        return st(this).stream;
      }
    }
    class AudioBuffer {
      constructor(o) {
        var c = o.numberOfChannels === undefined ? 1 : o.numberOfChannels >>> 0;
        if (
          c < 1 ||
          c > 32 ||
          !(o.length >= 1) ||
          !(o.sampleRate >= 3000 && o.sampleRate <= 768000)
        )
          throw err(
            "NotSupportedError",
            "The buffer options are not supported",
          );
        var d = [];
        for (var i = 0; i < c; i++) d.push(new Float32Array(o.length >>> 0));
        P.set(this, { d: d, rate: Number(o.sampleRate) });
      }
      get numberOfChannels() {
        return st(this).d.length;
      }
      get length() {
        return st(this).d[0].length;
      }
      get sampleRate() {
        return st(this).rate;
      }
      get duration() {
        return this.length / this.sampleRate;
      }
      getChannelData(i) {
        var d = st(this).d[i];
        if (!d)
          throw err("IndexSizeError", "The channel index is out of range");
        return d;
      }
      copyToChannel(src, i, at) {
        this.getChannelData(i).set(
          src.subarray(0, this.length - (at || 0)),
          at || 0,
        );
      }
      copyFromChannel(dst, i, at) {
        dst.set(
          this.getChannelData(i).subarray(at || 0, (at || 0) + dst.length),
        );
      }
    }
    class AudioWorklet {
      constructor(k) {
        if (k !== MAKE) throw new TypeError("Illegal constructor");
      }
      addModule() {
        return Promise.reject(
          err("NotSupportedError", "AudioWorklet is not supported"),
        );
      }
    }
    class AudioWorkletNode extends AudioNode {
      constructor(ctx, name) {
        if (!(ctx instanceof BaseAudioContext))
          throw new TypeError("The context is not an AudioContext");
        throw err(
          "InvalidStateError",
          "No processor is registered with the name '" + name + "'",
        );
      }
    }

    class MediaDevices extends EventTarget {
      constructor(k) {
        if (k !== MAKE) throw new TypeError("Illegal constructor");
        super();
      }
      getUserMedia(c) {
        c = c || {};
        if (!c.audio && !c.video)
          return Promise.reject(
            new TypeError(
              "Failed to execute 'getUserMedia' on 'MediaDevices': At least one of audio and video must be requested",
            ),
          );
        var tracks = [];
        if (c.audio) {
          if (rtc(7) !== 0)
            return Promise.reject(err("NotAllowedError", "Permission denied"));
          tracks.push(track("audio", "Default", false, undefined, false, true));
        }
        if (c.video) {
          var cam = rtc(10);
          if (cam === 3)
            return Promise.reject(
              err("NotFoundError", "Requested device not found"),
            );
          if (typeof cam !== "string")
            return Promise.reject(err("NotAllowedError", "Permission denied"));
          tracks.push(track("video", cam, false, undefined, true));
        }
        return Promise.resolve(new MediaStream(tracks));
      }
      getDisplayMedia() {
        return Promise.reject(err("NotAllowedError", "Permission denied"));
      }
      enumerateDevices() {
        var on = rtc(7) === 0,
          cam = rtc(10);
        function info(kind, id, name) {
          return {
            deviceId: on ? id : "",
            kind: kind,
            label: on ? name : "",
            groupId: on ? id : "",
            toJSON: function () {
              return {
                deviceId: this.deviceId,
                kind: this.kind,
                label: this.label,
                groupId: this.groupId,
              };
            },
          };
        }
        var list = [
          info("audioinput", "default", "Default"),
          info("audiooutput", "default", "Default"),
        ];
        if (typeof cam === "string")
          list.push(info("videoinput", "camera", cam));
        return Promise.resolve(list);
      }
      getSupportedConstraints() {
        return {
          deviceId: true,
          groupId: true,
          sampleRate: true,
          channelCount: true,
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
        };
      }
    }
    handlers(MediaDevices, ["devicechange"]);
    // `srcObject` takes a `MediaStream`: the element reports the size of the camera and plays at once. It paints no frame yet.
    (function () {
      var E = globalThis.HTMLMediaElement && HTMLMediaElement.prototype,
        so = E && Object.getOwnPropertyDescriptor(E, "srcObject");
      if (!so || !so.set) return;
      var on = new WeakMap(),
        play = E.play,
        pause = E.pause;
      function fire(el, names) {
        setTimeout(function () {
          if (!on.has(el)) return;
          names.forEach(function (n) {
            el.dispatchEvent(new Event(n));
          });
        }, 0);
      }
      // The key of the picture of a video track: `camera`, or `<connection>:<mid>` of a remote track.
      function pic(t) {
        var q = t && st(t),
          x = q && q.x && st(q.x);
        return !q
          ? ""
          : q.cam
            ? "camera"
            : x && x.mid !== null
              ? x.pc.id + ":" + x.mid
              : "";
      }
      // The camera gives its size; a remote video has the size of its newest picture.
      function size(el, k) {
        var m = on.get(el),
          t = m && m.stream.getVideoTracks()[0];
        if (!t) return 0;
        if (st(t).cam) return t.getSettings()[k] || 0;
        var wh = rtc(12, pic(t)).split(" ");
        return +wh[k === "width" ? 0 : 1] || 0;
      }
      function own(name, get, base) {
        var h = Object.getOwnPropertyDescriptor(E, name)
            ? E
            : HTMLVideoElement.prototype,
          d = Object.getOwnPropertyDescriptor(h, name) || {};
        Object.defineProperty(h, name, {
          configurable: true,
          enumerable: true,
          get: function () {
            return on.has(this) ? get(this) : d.get ? d.get.call(this) : base;
          },
          set: d.set,
        });
      }
      Object.defineProperty(E, "srcObject", {
        configurable: true,
        enumerable: true,
        get: function () {
          var m = on.get(this);
          return m ? m.stream : so.get.call(this);
        },
        set: function (v) {
          if (!(v instanceof MediaStream)) {
            if (on.delete(this)) rtc(11, this, "");
            return so.set.call(this, v);
          }
          so.set.call(this, null);
          var m = { stream: v, paused: !this.autoplay };
          on.set(this, m);
          rtc(11, this, pic(v.getVideoTracks()[0]));
          var rest = [
            "durationchange",
            "loadedmetadata",
            "resize",
            "loadeddata",
            "canplay",
            "canplaythrough",
          ].concat(this.autoplay ? ["play", "playing"] : []);
          var t = v.getVideoTracks()[0];
          if (!t || st(t).cam) return fire(this, ["loadstart"].concat(rest));
          // A remote video has a size at its first picture: a page reads `videoWidth` at `loadedmetadata` and `resize`. Look each
          // 200 ms while this stream is shown, and fire `resize` when the size changes.
          fire(this, ["loadstart"]);
          var el = this,
            w = 0,
            h = 0;
          (function look() {
            if (on.get(el) !== m) return;
            var nw = size(el, "width"),
              nh = size(el, "height");
            if (nw && (nw !== w || nh !== h)) {
              fire(el, w ? ["resize"] : rest);
              w = nw;
              h = nh;
            }
            setTimeout(look, 200);
          })();
        },
      });
      E.play = function () {
        var m = on.get(this);
        if (!m) return play.apply(this, arguments);
        if (m.paused) {
          m.paused = false;
          fire(this, ["play", "playing"]);
        }
        return Promise.resolve();
      };
      E.pause = function () {
        var m = on.get(this);
        if (!m) return pause.apply(this, arguments);
        if (!m.paused) {
          m.paused = true;
          fire(this, ["pause"]);
        }
      };
      own(
        "paused",
        function (el) {
          return on.get(el).paused;
        },
        true,
      );
      own(
        "readyState",
        function () {
          return 4;
        },
        0,
      );
      own(
        "duration",
        function () {
          return Infinity;
        },
        NaN,
      );
      own(
        "videoWidth",
        function (el) {
          return size(el, "width");
        },
        0,
      );
      own(
        "videoHeight",
        function (el) {
          return size(el, "height");
        },
        0,
      );
    })();
    var md = new MediaDevices(MAKE);
    P.set(md, {});

    [
      [RTCPeerConnection, "RTCPeerConnection"],
      [RTCSessionDescription, "RTCSessionDescription"],
      [RTCIceCandidate, "RTCIceCandidate"],
      [MediaStream, "MediaStream"],
      [MediaStreamTrack, "MediaStreamTrack"],
      [RTCRtpSender, "RTCRtpSender"],
      [RTCRtpReceiver, "RTCRtpReceiver"],
      [RTCRtpTransceiver, "RTCRtpTransceiver"],
      [RTCDataChannel, "RTCDataChannel"],
      [RTCSctpTransport, "RTCSctpTransport"],
      [MediaDevices, "MediaDevices"],
      [RTCStatsReport, "RTCStatsReport"],
      [BaseAudioContext, "BaseAudioContext"],
      [AudioContext, "AudioContext"],
      [AudioNode, "AudioNode"],
      [AudioParam, "AudioParam"],
      [AudioDestinationNode, "AudioDestinationNode"],
      [GainNode, "GainNode"],
      [AnalyserNode, "AnalyserNode"],
      [AudioBufferSourceNode, "AudioBufferSourceNode"],
      [MediaStreamAudioSourceNode, "MediaStreamAudioSourceNode"],
      [MediaStreamAudioDestinationNode, "MediaStreamAudioDestinationNode"],
      [AudioBuffer, "AudioBuffer"],
      [AudioWorklet, "AudioWorklet"],
      [AudioWorkletNode, "AudioWorkletNode"],
    ].forEach(function (c) {
      tag(c[0], c[1]);
      Object.defineProperty(globalThis, c[1], {
        value: c[0],
        writable: true,
        configurable: true,
      });
    });
    return md;
  };
})();
