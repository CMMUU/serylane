import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const read = name => readFileSync(new URL(`../src/${name}`, import.meta.url), 'utf8');
const compile = source => ts.transpileModule(source, {compilerOptions:{target:ts.ScriptTarget.ES2020,module:ts.ModuleKind.ESNext}}).outputText;
const {proxyPresentation} = await import(`data:text/javascript;base64,${Buffer.from(compile(read('proxy-state.ts'))).toString('base64')}`);
const {canStartRuntime} = await import(`data:text/javascript;base64,${Buffer.from(compile(read('runtime-start.ts'))).toString('base64')}`);
const {PageReads} = await import(`data:text/javascript;base64,${Buffer.from(compile(read('read-coordinator.ts'))).toString('base64')}`);
const {canStopSession,sessionResumePresentation} = await import(`data:text/javascript;base64,${Buffer.from(compile(read('session-resume.ts'))).toString('base64')}`);
const input = (mode='system_proxy', phase='running', active=true) => ({mode, runtime:{phase,message:'fixture',lastError:null},systemProxy:{active}});

test('stopped service keeps the remembered mode without checked switches or running lights', () => {
  for (const mode of ['system_proxy','tun','manual']) {
    const result=proxyPresentation(input(mode,'stopped',false));
    assert.equal(result.label,'已关闭'); assert.equal(result.active,false);
    assert.equal(result.systemProxyActive,false); assert.equal(result.tunActive,false);
  }
});
test('system proxy needs an owned active OS setting and a live core', () => {
  assert.equal(proxyPresentation(input()).state,'system_proxy');
  assert.equal(proxyPresentation(input('system_proxy','running',false)).state,'unavailable');
  assert.equal(proxyPresentation(input('system_proxy','stopped',true)).state,'error');
  assert.equal(proxyPresentation({...input(),systemProxy:null}).state,'checking');
});
test('TUN needs a verified current ingress instead of the helper installation flag', () => {
  assert.equal(proxyPresentation(input('tun','running',false)).state,'checking');
  for(const state of ['unknown','stopped']) assert.equal(proxyPresentation({...input('tun','running',false),ingress:{state,message:'pending'}}).state,'checking');
  assert.equal(proxyPresentation({...input('tun','running',false),ingress:{state:'unavailable',message:'route missing'}}).state,'unavailable');
  const ready=proxyPresentation({...input('tun','running',false),ingress:{state:'tun',message:'verified'}});
  assert.equal(ready.label,'TUN 运行中'); assert.equal(ready.tunActive,true);
});
test('explicit advanced Manual is a local listener, not a normal shutdown or global takeover', () => {
  const local=proxyPresentation(input('manual','running',false));
  assert.equal(local.state,'local_only'); assert.equal(local.active,false);
  assert.match(local.label,/本地代理/);
});
test('transition, read and stop failures cannot reuse a ready indicator', () => {
  for(const activity of ['starting','stopping','switching','restoring','working']) assert.equal(proxyPresentation({...input(),activity}).state,'checking');
  assert.equal(proxyPresentation({...input(),activity:'stopping'}).label,'正在关闭代理');
  assert.equal(proxyPresentation({...input(),readIssue:'IPC timeout'}).active,false);
  assert.equal(proxyPresentation({...input('tun','stopped',false),stopIssue:'cleanup failed'}).label,'关闭未完成');
  assert.equal(proxyPresentation(input('system_proxy','crashed',false)).state,'error');
});

const main=read('main.ts');
function stopFixture(mode='system_proxy', fail=false) {
  const calls=[];
  const noop=()=>{};
  const environment={proxyControlSnapshot:null,proxyControlsPending:()=>false,
    acceptProxyControl:()=>{},refreshBase:()=>{},runtimeActionInFlight:false,networkModeSwitching:false,settingsSaving:false,manualModeSwitching:false,domainRouteChanging:false,runtimeActivity:null,proxyStopIssue:'',runtimeMutationRevision:0,
    store:{settings:{networkMode:mode},runtime:{phase:'running'},systemProxy:{active:mode==='system_proxy'},activeProfile:{}},
    desiredRunning:true,routeEnabled:true,
    connectionFeedback:{clearIssue:noop,showError:()=>calls.push('error')},
    localRouting:{invalidate:()=>calls.push('invalidate'),refresh:async()=>{assert.equal(environment.runtimeActionInFlight,false);calls.push('route-read');}},
    themeController:{snapshot:{}},renderHeader:noop,renderOverview:noop,renderAppearance:noop,
    toast:()=>calls.push('success'),errorMessage:e=>e.message,friendlyError:e=>({title:e.message,description:'',action:'refresh',details:''}),
    api:{settings:async()=>environment.store.settings,proxyControlAction:async req=>{
      assert.equal(req.action,'stop');calls.push('stop');environment.desiredRunning=false;
      if(fail){environment.proxyControlSnapshot={network:{label:'关闭未完成'}};throw Error('cleanup failed');}
      environment.store.runtime.phase='stopped';environment.store.systemProxy.active=false;
    }},
    refreshRuntimeOnly:async allowed=>{assert.equal(allowed,true);assert.equal(environment.runtimeActionInFlight,true);calls.push('readback');},refreshConnectionFeedback:async()=>{},refreshSessionResume:async()=>calls.push('resume-read'),
  };
  environment.setLocalizedText = (node, text) => { node.textContent = text ?? ""; };
  environment.setPlainText = (node, text, fallback) => { node.textContent = text ?? fallback; };
  vm.createContext(environment);
  vm.runInContext(compile(main.slice(main.indexOf('async function runProxyControl('),main.indexOf('function toggleGlobalNetworkMode('))),environment);
  return {environment,calls,stop:()=>environment.stopRuntime()};
}
test('ordinary Stop preserves the last mode and route policy while cancelling running intent', async () => {
  for(const mode of ['system_proxy','tun']) {
    const f=stopFixture(mode);await f.stop();
    assert.equal(f.environment.store.settings.networkMode,mode);
    assert.equal(f.environment.routeEnabled,true);
    assert.equal(f.environment.desiredRunning,false);
    assert.equal(f.environment.store.runtime.phase,'stopped');
    assert.deepEqual(f.calls,['invalidate','stop','readback','invalidate','route-read','resume-read']);
  }
});
test('failed Stop is visible, keeps actual running state and still refreshes route state', async () => {
  const f=stopFixture('tun',true);await f.stop();
  assert.equal(f.environment.proxyStopIssue,'cleanup failed');
  assert.equal(f.environment.store.runtime.phase,'running');
  assert.equal(f.environment.routeEnabled,true);
  assert.equal(f.environment.desiredRunning,false);
  assert.ok(!f.calls.includes('success'));assert.ok(f.calls.includes('error'));assert.ok(f.calls.includes('route-read'));
});
test('Stop does not overlap a runtime, settings, mode or route write', async () => {
  for (const busy of ['runtimeActionInFlight','networkModeSwitching','settingsSaving','manualModeSwitching','domainRouteChanging']) {
    const f=stopFixture();f.environment[busy]=true;await f.stop();assert.deepEqual(f.calls,[],busy);
  }
});

function baseReadFixture() {
  const noop=()=>{},calls=[],elements=new Map();
  const element=id=>{if(!elements.has(id))elements.set(id,{textContent:'',disabled:false,title:'',classList:{toggle:noop},setAttribute:noop});return elements.get(id);};
  const profile={id:'p',activeRevisionId:'r',displayName:'测试订阅'};
  let failRuntimeOnce=false,settingsWait=null,osProxyActive=true,corePhase='running';
  const environment={overviewExtension:null,proxyControlSnapshot:null,proxyControlsPending:()=>Boolean(environment.proxyControlSnapshot?.busy),refreshBase:noop,
    store:{view:'overview',settings:{networkMode:'system_proxy',theme:'system'},runtime:{phase:'running'},systemProxy:{active:true},activeProfile:{profile},profiles:[profile],subscriptions:[],tunHelper:null,manualOutbound:null,selectedProfile:null},
    runtimeActionInFlight:false,networkModeSwitching:false,domainRouteChanging:false,settingsSaving:false,manualModeSwitching:false,
    runtimeActivity:null,staleNetworkProjectionSerial:0,proxyReadIssue:'',proxyStopIssue:'',verifiedIngress:null,runtimeMutationRevision:0,baseReadSequence:0,runtimeReadSequence:0,proxyReadSequence:0,overviewNodeDetails:{},baseLoading:false,
    sessionResumeStatus:null,startupStatus:null,NAV_ITEMS:[{id:'overview',label:'概览'}],desiredRunning:true,
    proxyPresentation,canStartRuntime,canStopSession,sessionResumePresentation,modeLabel:m=>m,
    document:{documentElement:{dataset:{}}},$:element,pageReads:new PageReads(),dataContext:()=>'',
    action:async(_message,run)=>run(),errorMessage:e=>e.message,friendlyError:e=>({title:e.message,description:'',action:'refresh',details:''}),
    localRouting:{render:noop,invalidate:()=>calls.push('invalidate'),refresh:async()=>calls.push('route-read')},
    connectionFeedback:{clearIssue:noop,showError:noop},themeController:{mutationRevision:0,snapshot:{preference:'system'},sync:()=>true},
    renderOverview:noop,renderProfiles:noop,renderSubscriptions:noop,renderManualMode:noop,renderSettings:noop,renderOpenAiPolicy:noop,renderGlobalTraffic:noop,renderTunHelper:noop,renderAppearance:noop,
    invalidateNodeDetailsContext:noop,newestSubscriptionStatus:(_old,next)=>next,synchronizedProfiles:profiles=>profiles,
    openAiCosts:{refresh:async()=>{}},scheduleAutomaticUpdateCheck:noop,refreshSessionResume:async()=>{},refreshProxies:async()=>{},refreshConnectionFeedback:async()=>{},toast:noop,
    api:{
      appInfo:async()=>({version:'0.7.36',targetOs:'windows',targetArch:'x86_64'}),
      settings:async()=>{if(settingsWait)await settingsWait;return {networkMode:'system_proxy',theme:'system'};},
      binary:async()=>({}),runtime:async()=>{calls.push('runtime');if(failRuntimeOnce){failRuntimeOnce=false;throw Error('transient IPC timeout');}return {phase:corePhase};},
      systemProxy:async()=>({active:osProxyActive}),profiles:async()=>[profile],subscriptions:async()=>[],activeProfile:async()=>({profile}),
      openAiPolicyTask:async()=>null,globalTraffic:async()=>null,manualOutbound:async()=>null,tunHelperStatus:async()=>null,
      proxyControlStatus:async()=>({serial:calls.length,completed:0,busy:null,
        network:proxyPresentation(input('system_proxy',corePhase,osProxyActive)),canStart:corePhase==='stopped',canStop:corePhase==='running',canSwitch:true,tunSupported:true}),
      proxyControlAction:async(req)=>{assert.equal(req.action,'stop');calls.push('stop');corePhase='stopped';osProxyActive=false;environment.desiredRunning=false;
        return {serial:2,completed:1,busy:null,network:proxyPresentation(input('system_proxy','stopped',false)),canStart:true,canStop:false,canSwitch:true,tunSupported:true};
      },
    },
  };
  environment.setLocalizedText = (node, text) => { node.textContent = text ?? ""; };
  environment.setPlainText = (node, text, fallback) => { node.textContent = text ?? fallback; };
  vm.createContext(environment);
  const sources=[
    main.slice(main.indexOf('function currentProxyPresentation()'),main.indexOf('function renderOverview()')),
    main.slice(main.indexOf('function refreshRuntimeOnly('),main.indexOf('async function startRuntime(')),
    main.slice(main.indexOf('async function stopRuntime()'),main.indexOf('function toggleGlobalNetworkMode(')),
    main.slice(main.indexOf('async function performBaseRead()'),main.indexOf('function renderSessionResume()')),
  ];
  vm.runInContext(compile(sources.join('\n')),environment);
  return {environment,calls,control:element,failNextRuntime:()=>{failRuntimeOnce=true;},waitForSettings:promise=>{settingsWait=promise;},refresh:()=>environment.performBaseRead(),stop:()=>environment.stopRuntime()};
}

test('a verified shared Stop is not undone by an older WebView status failure',async()=>{
  const f=baseReadFixture();f.failNextRuntime();await f.stop();
  assert.equal(f.environment.desiredRunning,false);
  assert.equal(f.environment.proxyReadIssue,'transient IPC timeout');
  assert.equal(f.control('#global-start').disabled,false);
  assert.equal(f.control('#application-runtime-state').textContent,'已关闭');
  assert.equal(await f.refresh(),true);
  assert.equal(f.environment.proxyReadIssue,'');
  assert.equal(f.control('#application-runtime-state').textContent,'已关闭');
  assert.equal(f.control('#global-start').disabled,false);
  assert.equal(f.control('#global-stop').disabled,true);
  assert.deepEqual(f.calls.filter(c=>c==='stop'),['stop'],'refresh is read-only');
});

test('a base read invalidated by a newer operation cannot clear the unresolved status error',async()=>{
  const f=baseReadFixture();f.environment.proxyReadIssue='unresolved IPC error';f.environment.renderHeader();
  let release;const gate=new Promise(resolve=>{release=resolve;});f.waitForSettings(gate);
  const reading=f.refresh();await new Promise(resolve=>setImmediate(resolve));
  f.environment.runtimeMutationRevision++;release();
  assert.equal(await reading,false);
  assert.equal(f.environment.proxyReadIssue,'unresolved IPC error');
  f.environment.renderHeader();assert.equal(f.control('#global-start').disabled,true);
});

test('an incomplete Stop leaves retry Stop available and forbids starting a duplicate live core',async()=>{
  const f=baseReadFixture();f.environment.api.proxyControlAction=async()=>{f.environment.desiredRunning=false;
    f.environment.proxyControlSnapshot={serial:2,completed:1,busy:null,canStart:false,canStop:true,canSwitch:true,
      network:proxyPresentation({...input(),stopIssue:'proxy cleanup failed'})};
    throw Error('proxy cleanup failed');};
  await f.stop();
  assert.equal(f.environment.store.runtime.phase,'running');
  assert.equal(f.control('#application-runtime-state').textContent,'关闭未完成');
  assert.equal(f.control('#global-start').disabled,true);
  assert.equal(f.control('#global-stop').disabled,false);
});

test('native Stop signals invalidate route state and read the current runtime without changing it',async()=>{
  const calls=[];
  const env={proxyControlsPending:()=>false,appLifecycle:{paused:false},runtimeActionInFlight:false,networkModeSwitching:false,settingsSaving:false,manualModeSwitching:false,domainRouteChanging:false,runtimeMutationRevision:7,proxyStopIssue:'',
    localRouting:{invalidate:()=>calls.push('invalidate'),refresh:async()=>calls.push('route-read')},
    refreshRuntimeOnly:async()=>calls.push('runtime-read'),refreshSessionResume:async()=>calls.push('resume-read')};
  vm.createContext(env);
  vm.runInContext(compile(main.slice(main.indexOf('async function refreshAfterNativeStop('),main.indexOf('async function startRuntime('))),env);
  await env.refreshAfterNativeStop(true);
  assert.equal(env.runtimeMutationRevision,8);
  assert.deepEqual(calls,['invalidate','runtime-read','route-read','resume-read']);
  calls.length=0;await env.refreshAfterNativeStop(false);assert.match(env.proxyStopIssue,/清理未完成/);
  assert.deepEqual(calls,['invalidate','runtime-read','route-read','resume-read']);
  for(const busy of ['runtimeActionInFlight','networkModeSwitching','settingsSaving','manualModeSwitching','domainRouteChanging']) {
    env[busy]=true;calls.length=0;await env.refreshAfterNativeStop();assert.deepEqual(calls,[],busy);env[busy]=false;
  }
  env.appLifecycle.paused=true;calls.length=0;await env.refreshAfterNativeStop();assert.deepEqual(calls,[]);
});

test('automatic restoration keeps Stop cancellable while modes and Start wait for acceptance',()=>{
  const f=baseReadFixture();f.environment.store.runtime.phase='stopped';f.environment.store.systemProxy.active=false;
  for (const phase of ['pending','restoring','waiting_network']) {
    f.environment.sessionResumeStatus={phase,message:'restoring'};f.environment.renderHeader();
    assert.equal(f.control('#application-runtime-state').textContent,'正在恢复代理');
    assert.equal(f.control('#global-start').disabled,true);
    assert.equal(f.control('#global-stop').disabled,false);
    assert.equal(f.control('#global-system-proxy').disabled,true);
    assert.equal(f.control('#global-tun').disabled,true);
  }
  f.environment.sessionResumeStatus={phase:'idle',message:'stopped'};f.environment.renderHeader();
  assert.equal(f.control('#application-runtime-state').textContent,'已关闭');
  assert.equal(f.control('#global-start').disabled,false);
});

test('out-of-order snapshots from panel and main window cannot overwrite the last accepted state',()=>{
  const f=baseReadFixture();
  const active={serial:9,completed:1,busy:null,network:proxyPresentation(input()),canStart:false,canStop:true,canSwitch:true,tunSupported:true};
  f.environment.acceptProxyControl(active);
  f.environment.acceptProxyControl({...active,serial:8,network:proxyPresentation(input('system_proxy','stopped',false)),canStart:true});
  assert.equal(f.control('#application-runtime-state').textContent,'系统代理运行中');
  assert.equal(f.control('#global-start').disabled,true);
  f.environment.acceptProxyControl({...active,serial:10,busy:'routing'});
  assert.equal(f.control('#application-runtime-state').textContent,'正在应用路由');
  assert.equal(f.control('#global-stop').disabled,true);
});

test('preview rechecks routes once after a late helper changes the verification key', async () => {
  const {environment: env} = baseReadFixture();
  const settle = () => new Promise(resolve => setImmediate(resolve));
  env.overviewExtension = {header() {}};
  const calls = [];
  env.localRouting.refresh = async quiet => { calls.push(quiet); };
  env.api.tunHelperStatus = async () => ({state:'ready', runtimeRunning:false});
  let finish;
  env.refreshHelperStatus(new Promise(resolve => { finish = resolve; }));
  await settle();
  assert.equal(env.store.tunHelper.state, 'ready');
  // A second IPC read returns an equivalent, but different object.
  env.refreshHelperStatus();
  await settle();
  assert.deepEqual(calls, []);
  finish();
  await settle();
  assert.deepEqual(calls, [true]);
  env.refreshHelperStatus();
  await settle();
  assert.deepEqual(calls, [true]);
  env.api.tunHelperStatus = async () => ({state:'ready', runtimeRunning:true});
  env.refreshHelperStatus();
  await settle();
  assert.deepEqual(calls, [true, true]);
  env.overviewExtension = null;
  env.api.tunHelperStatus = async () => ({state:'missing', runtimeRunning:false});
  env.refreshHelperStatus();
  await settle();
  assert.deepEqual(calls, [true, true], 'normal edition has no extra route reads');
});

test('out-of-order helper snapshots never republish an older route state', async () => {
  const {environment: env} = baseReadFixture();
  const settle = () => new Promise(resolve => setImmediate(resolve));
  const pending = [], calls = [];
  env.overviewExtension = {header() {}};
  env.api.tunHelperStatus = () => new Promise(resolve => pending.push(resolve));
  env.localRouting.refresh = async quiet => calls.push(quiet);
  env.refreshHelperStatus();
  env.refreshHelperStatus();
  pending[1]({state:'ready',runtimeRunning:true});
  await settle();
  pending[0]({state:'missing',runtimeRunning:false});
  await settle();
  env.refreshHelperStatus();
  env.runtimeMutationRevision++;
  pending[2]({state:'missing',runtimeRunning:false});
  await settle();
  assert.equal(env.store.tunHelper.state, 'ready');
  assert.equal(env.store.tunHelper.runtimeRunning, true);
  assert.deepEqual(calls, [true]);
});
