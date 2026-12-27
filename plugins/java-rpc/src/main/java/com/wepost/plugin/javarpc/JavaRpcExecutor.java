package com.wepost.plugin.javarpc;

import com.alibaba.fastjson2.JSON;
import com.alibaba.fastjson2.JSONArray;
import com.alibaba.fastjson2.JSONObject;
import com.alibaba.fastjson2.JSONWriter;

import java.io.BufferedReader;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.InvalidClassException;
import java.io.ObjectInputStream;
import java.io.ObjectOutputStream;
import java.io.ObjectStreamClass;
import java.io.OutputStream;
import java.io.PrintStream;
import java.io.PushbackInputStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.lang.reflect.Type;
import java.net.HttpURLConnection;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Enumeration;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import java.util.zip.GZIPInputStream;

/**
 * WePost Java Serialization RPC Executor.
 *
 * Modes:
 *   1) One-shot mode (default):
 *        stdin  -> JSON: { url, headers, timeoutMs, pluginConfig, payload }
 *        stdout -> JSON: { ok, status, durationMs, headers, body, rawError }
 *   2) Persistent daemon mode (`--daemon`):
 *        NDJSON request/response loop over stdin/stdout with cached URLClassLoader
 *        and HTTP keep-alive reuse, eliminating per-request JVM cold starts.
 *   3) Security & unit self-test mode (`--self-test`):
 *        Verifies deserialization gadget filter, proxy resolution, and overload scoring.
 */
public final class JavaRpcExecutor {

    private static final String DEFAULT_COMMON_REQ_CLASS =
            "com.travelsky.blueskycenter.actions.transfermodel.CommonReq";

    private static final int MAX_DESER_CLASSES = 4096;

    /** Known high-risk gadget / RCE class prefixes that are unconditionally blocked. */
    private static final String[] BLOCKED_DESER_PREFIXES = new String[]{
            "java.lang.ProcessBuilder",
            "java.lang.Runtime",
            "java.lang.UNIXProcess",
            "javax.script.",
            "javax.management.",
            "javax.naming.",
            "com.sun.rowset.",
            "com.sun.org.apache.xalan.",
            "com.sun.org.apache.bcel.",
            "com.sun.jndi.",
            "sun.reflect.annotation.AnnotationInvocationHandler",
            "org.apache.commons.collections.",
            "org.apache.commons.collections4.",
            "org.apache.commons.beanutils.",
            "org.apache.xalan.",
            "org.springframework.beans.factory.",
            "org.springframework.jndi.",
            "org.springframework.aop.",
            "com.mchange.v2.",
            "org.codehaus.groovy.",
            "groovy.lang.",
            "bsh.",
            "clojure.",
            "javassist.",
            "org.mozilla.javascript.",
            "org.hibernate.",
            "com.fasterxml.jackson.databind.node.POJONode",
            "com.alibaba.fastjson."
    };

    /** Safe JDK packages allowed during RPC response deserialization. */
    private static final String[] SAFE_JDK_PREFIXES = new String[]{
            "java.lang.",
            "java.util.",
            "java.math.",
            "java.time.",
            "java.sql.",
            "java.io.Serializable",
            "java.net.URI",
            "java.net.URL"
    };

    private static final class CachedLoader {
        final String cacheKey;
        final URLClassLoader loader;
        final Set<String> jarPackages;

        CachedLoader(String cacheKey, URLClassLoader loader, Set<String> jarPackages) {
            this.cacheKey = cacheKey;
            this.loader = loader;
            this.jarPackages = jarPackages;
        }
    }

    private static final Map<String, CachedLoader> LOADER_CACHE =
            new LinkedHashMap<String, CachedLoader>(8, 0.75f, true) {
                @Override
                protected boolean removeEldestEntry(Map.Entry<String, CachedLoader> eldest) {
                    if (size() > 6) {
                        try {
                            eldest.getValue().loader.close();
                        } catch (IOException ignored) {
                        }
                        return true;
                    }
                    return false;
                }
            };

    public static void main(String[] args) {
        if (args != null) {
            for (String a : args) {
                if ("--self-test".equals(a)) {
                    runSelfTest();
                    return;
                }
                if ("--daemon".equals(a)) {
                    runDaemonLoop();
                    return;
                }
            }
        }

        final PrintStream protocolOut = System.out;
        System.setOut(System.err);
        try {
            String stdinRaw = readAllUtf8(System.in).trim();
            Map<String, Object> result = handleSingleRequest(stdinRaw, false);
            protocolOut.println(JSON.toJSONString(result, JSONWriter.Feature.ReferenceDetection));
            protocolOut.flush();
        } catch (Throwable t) {
            t.printStackTrace(System.err);
            Map<String, Object> err = baseResult();
            err.put("rawError", formatThrowable(t));
            protocolOut.println(JSON.toJSONString(err, JSONWriter.Feature.ReferenceDetection));
            protocolOut.flush();
        }
    }

    private static void runDaemonLoop() {
        final PrintStream protocolOut = System.out;
        System.setOut(System.err);
        System.setProperty("http.keepAlive", "true");
        System.setProperty("http.maxConnections", "16");

        try (BufferedReader reader = new BufferedReader(
                new InputStreamReader(System.in, StandardCharsets.UTF_8))) {
            String line;
            while ((line = reader.readLine()) != null) {
                String trimmed = line.trim();
                if (trimmed.isEmpty()) {
                    continue;
                }
                if ("__PING__".equals(trimmed)) {
                    protocolOut.println("{\"pong\":true}");
                    protocolOut.flush();
                    continue;
                }
                if ("__SHUTDOWN__".equals(trimmed)) {
                    break;
                }
                Map<String, Object> result = handleSingleRequest(trimmed, true);
                protocolOut.println(JSON.toJSONString(result, JSONWriter.Feature.ReferenceDetection));
                protocolOut.flush();
            }
        } catch (Throwable t) {
            t.printStackTrace(System.err);
        } finally {
            for (CachedLoader c : LOADER_CACHE.values()) {
                try {
                    c.loader.close();
                } catch (IOException ignored) {
                }
            }
            LOADER_CACHE.clear();
        }
    }

    private static Map<String, Object> baseResult() {
        Map<String, Object> result = new LinkedHashMap<String, Object>();
        result.put("ok", false);
        result.put("status", 0);
        result.put("durationMs", 0L);
        result.put("headers", new LinkedHashMap<String, String>());
        result.put("body", null);
        result.put("rawError", null);
        return result;
    }

    private static Map<String, Object> handleSingleRequest(String stdinRaw, boolean useCache) {
        final long startNanos = System.nanoTime();
        Map<String, Object> result = baseResult();
        URLClassLoader ephemeralLoader = null;

        try {
            if (stdinRaw == null || stdinRaw.isEmpty()) {
                throw new IllegalArgumentException("Empty stdin JSON payload");
            }

            JSONObject input = JSON.parseObject(stdinRaw);
            String urlStr = trimToEmpty(input.getString("url"));
            if (urlStr.isEmpty()) {
                throw new IllegalArgumentException("Target URL is required");
            }

            int timeoutMs = input.getIntValue("timeoutMs");
            if (timeoutMs <= 0) {
                timeoutMs = 30000;
            }

            JSONObject headersJson = input.getJSONObject("headers");
            JSONObject pluginConfig = input.getJSONObject("pluginConfig");
            JSONObject payload = input.getJSONObject("payload");
            if (payload == null) {
                throw new IllegalArgumentException("Missing 'payload' object in stdin JSON");
            }

            List<String> jarPaths = extractStringList(payload.get("jarPaths"));
            if (pluginConfig != null) {
                List<String> extraJars = extractStringList(pluginConfig.get("defaultJarPaths"));
                for (String p : extraJars) {
                    if (!jarPaths.contains(p)) {
                        jarPaths.add(p);
                    }
                }
            }

            String serviceName = trimToEmpty(payload.getString("serviceName"));
            String methodName = trimToEmpty(payload.getString("methodName"));
            boolean gzipResponse = !payload.containsKey("gzipResponse")
                    || payload.getBooleanValue("gzipResponse");
            String reqClassName = trimToEmpty(payload.getString("reqClassName"));
            if (reqClassName.isEmpty()) {
                reqClassName = DEFAULT_COMMON_REQ_CLASS;
            }

            if (serviceName.isEmpty()) {
                throw new IllegalArgumentException("Field 'serviceName' is required");
            }
            if (methodName.isEmpty()) {
                throw new IllegalArgumentException("Field 'methodName' is required");
            }

            JSONArray paramsArray = parseParamsArray(payload.get("params"));

            // 1. Acquire isolated URLClassLoader + allowed package set from contract JARs
            CachedLoader loaded = acquireClassLoader(jarPaths, useCache);
            if (!useCache) {
                ephemeralLoader = loaded.loader;
            }
            URLClassLoader jarClassLoader = loaded.loader;
            Set<String> allowedPackages = new HashSet<String>(loaded.jarPackages);
            if (payload.containsKey("allowedPackages")) {
                allowedPackages.addAll(extractStringList(payload.get("allowedPackages")));
            }
            if (pluginConfig != null && pluginConfig.containsKey("allowedPackages")) {
                allowedPackages.addAll(extractStringList(pluginConfig.get("allowedPackages")));
            }

            ClassLoader prevTccl = Thread.currentThread().getContextClassLoader();
            Thread.currentThread().setContextClassLoader(jarClassLoader);
            try {
                // 2. Load service class and resolve target method (type-aware overload scoring)
                Class<?> serviceClass = Class.forName(serviceName, false, jarClassLoader);
                Method targetMethod = resolveTargetMethod(serviceClass, methodName, paramsArray);
                Type[] paramTypes = targetMethod.getGenericParameterTypes();

                // 3. Deserialize JSON array items into exact Java parameter objects
                Object[] javaParams = new Object[paramTypes.length];
                for (int i = 0; i < paramTypes.length; i++) {
                    Object rawItem = i < paramsArray.size() ? paramsArray.get(i) : null;
                    if (rawItem == null) {
                        javaParams[i] = null;
                    } else {
                        String itemJson = JSON.toJSONString(rawItem);
                        javaParams[i] = JSON.parseObject(itemJson, paramTypes[i]);
                    }
                }

                // 4. Construct CommonReq via reflection
                Object commonReq = buildCommonReq(
                        jarClassLoader, reqClassName, serviceName, methodName, javaParams);

                // 5. Serialize CommonReq using ObjectOutputStream
                byte[] serializedBody = serializeObject(commonReq);

                // 6. Send HTTP POST request
                HttpURLConnection conn = (HttpURLConnection) new URL(urlStr).openConnection();
                conn.setRequestMethod("POST");
                conn.setDoOutput(true);
                conn.setDoInput(true);
                conn.setConnectTimeout(Math.min(timeoutMs, 10000));
                conn.setReadTimeout(timeoutMs);

                boolean hasContentType = false;
                if (headersJson != null) {
                    for (Map.Entry<String, Object> entry : headersJson.entrySet()) {
                        if (entry.getKey() != null && entry.getValue() != null) {
                            String k = entry.getKey().trim();
                            if (!k.isEmpty()) {
                                if ("content-type".equalsIgnoreCase(k)) {
                                    hasContentType = true;
                                }
                                conn.setRequestProperty(k, String.valueOf(entry.getValue()));
                            }
                        }
                    }
                }
                if (!hasContentType) {
                    conn.setRequestProperty("Content-Type", "application/x-java-serialized-object");
                }
                conn.setRequestProperty("Content-Length", String.valueOf(serializedBody.length));

                try (OutputStream os = conn.getOutputStream()) {
                    os.write(serializedBody);
                    os.flush();
                }

                int status = conn.getResponseCode();
                result.put("status", status);

                Map<String, String> respHeaders = new LinkedHashMap<String, String>();
                for (Map.Entry<String, List<String>> h : conn.getHeaderFields().entrySet()) {
                    if (h.getKey() != null && h.getValue() != null && !h.getValue().isEmpty()) {
                        respHeaders.put(h.getKey(), String.join(", ", h.getValue()));
                    }
                }
                result.put("headers", respHeaders);

                InputStream rawStream = status >= 400 ? conn.getErrorStream() : conn.getInputStream();
                if (rawStream == null) {
                    result.put("ok", status >= 200 && status < 300);
                    result.put("body", null);
                } else {
                    byte[] respBytes = readAllBytes(rawStream);
                    if (respBytes.length == 0) {
                        result.put("ok", status >= 200 && status < 300);
                        result.put("body", null);
                    } else {
                        Object respObj = deserializeResponse(
                                respBytes, gzipResponse, jarClassLoader, allowedPackages);
                        Object jsonBody = normalizeResponseObject(respObj);
                        result.put("body", jsonBody);

                        Throwable remoteEx = extractRemoteException(respObj);
                        if (remoteEx != null) {
                            result.put("ok", true);
                            result.put("rawError", remoteEx.getClass().getName() + ": " + remoteEx.getMessage());
                        } else {
                            result.put("ok", status >= 200 && status < 400);
                            if (status >= 400) {
                                result.put("rawError", "HTTP " + status + " from RPC endpoint");
                            }
                        }
                    }
                }
            } finally {
                Thread.currentThread().setContextClassLoader(prevTccl);
            }
        } catch (Throwable t) {
            t.printStackTrace(System.err);
            result.put("ok", false);
            result.put("rawError", formatThrowable(t));
        } finally {
            if (ephemeralLoader != null) {
                try {
                    ephemeralLoader.close();
                } catch (IOException ignored) {
                }
            }
            long durationMs = (System.nanoTime() - startNanos) / 1_000_000L;
            result.put("durationMs", durationMs);
        }
        return result;
    }

    private static CachedLoader acquireClassLoader(List<String> jarPaths, boolean useCache)
            throws IOException {
        List<File> jarFiles = collectJarFiles(jarPaths);
        if (jarFiles.isEmpty()) {
            throw new IllegalArgumentException("No valid .jar files found in jarPaths: " + jarPaths);
        }

        StringBuilder keyBuilder = new StringBuilder();
        URL[] urls = new URL[jarFiles.size()];
        for (int i = 0; i < jarFiles.size(); i++) {
            File f = jarFiles.get(i);
            urls[i] = f.toURI().toURL();
            keyBuilder.append(f.getAbsolutePath()).append(':').append(f.lastModified()).append(';');
        }
        String cacheKey = keyBuilder.toString();

        if (useCache) {
            CachedLoader existing = LOADER_CACHE.get(cacheKey);
            if (existing != null) {
                return existing;
            }
        }

        Set<String> jarPackages = scanJarPackagePrefixes(jarFiles);
        // Isolate contract JARs from plugin's own shaded dependencies using bootstrap/platform parent.
        ClassLoader isolatedParent = resolvePlatformClassLoader();
        URLClassLoader loader = new URLClassLoader(urls, isolatedParent);
        CachedLoader entry = new CachedLoader(cacheKey, loader, jarPackages);
        if (useCache) {
            LOADER_CACHE.put(cacheKey, entry);
        }
        return entry;
    }

    private static ClassLoader resolvePlatformClassLoader() {
        try {
            Method m = ClassLoader.class.getMethod("getPlatformClassLoader");
            return (ClassLoader) m.invoke(null);
        } catch (Throwable ignored) {
            // JDK 8 fallback: extension classloader (parent of application classloader)
            ClassLoader app = JavaRpcExecutor.class.getClassLoader();
            return app != null ? app.getParent() : null;
        }
    }

    private static Set<String> scanJarPackagePrefixes(List<File> jarFiles) {
        Set<String> pkgs = new HashSet<String>();
        for (File jf : jarFiles) {
            try (JarFile jar = new JarFile(jf)) {
                Enumeration<JarEntry> entries = jar.entries();
                while (entries.hasMoreElements()) {
                    JarEntry entry = entries.nextElement();
                    String name = entry.getName();
                    if (name.endsWith(".class") && !name.startsWith("META-INF/")) {
                        int slash = name.lastIndexOf('/');
                        if (slash > 0) {
                            String pkg = name.substring(0, slash).replace('/', '.') + ".";
                            pkgs.add(pkg);
                        }
                    }
                }
            } catch (IOException e) {
                System.err.println("[wepost-java-rpc] Failed to scan JAR packages in "
                        + jf.getAbsolutePath() + ": " + e.getMessage());
            }
        }
        return pkgs;
    }

    private static List<File> collectJarFiles(List<String> paths) {
        List<File> files = new ArrayList<File>();
        for (String raw : paths) {
            if (raw == null || raw.trim().isEmpty()) {
                continue;
            }
            File f = new File(raw.trim());
            if (!f.exists()) {
                System.err.println("[wepost-java-rpc] Warning: jarPath does not exist: " + raw);
                continue;
            }
            if (f.isFile() && f.getName().toLowerCase().endsWith(".jar")) {
                files.add(f);
            } else if (f.isDirectory()) {
                scanJarsInDirectory(f, files);
            }
        }
        return files;
    }

    private static void scanJarsInDirectory(File dir, List<File> out) {
        File[] children = dir.listFiles();
        if (children == null) {
            return;
        }
        Arrays.sort(children);
        for (File child : children) {
            if (child.isDirectory()) {
                scanJarsInDirectory(child, out);
            } else if (child.isFile() && child.getName().toLowerCase().endsWith(".jar")) {
                out.add(child);
            }
        }
    }

    static Method resolveTargetMethod(Class<?> clazz, String methodName, JSONArray paramsArray)
            throws NoSuchMethodException {
        int argCount = paramsArray != null ? paramsArray.size() : 0;
        List<Method> exactMatches = new ArrayList<Method>();
        List<Method> nameMatches = new ArrayList<Method>();
        for (Method m : clazz.getMethods()) {
            if (m.getName().equals(methodName)) {
                nameMatches.add(m);
                if (m.getParameterTypes().length == argCount) {
                    exactMatches.add(m);
                }
            }
        }
        if (exactMatches.size() == 1) {
            return exactMatches.get(0);
        }
        if (exactMatches.size() > 1) {
            // Score overloaded methods by JSON parameter type compatibility
            Method best = exactMatches.get(0);
            int bestScore = Integer.MIN_VALUE;
            for (Method m : exactMatches) {
                int score = scoreOverload(m.getParameterTypes(), paramsArray);
                if (score > bestScore) {
                    bestScore = score;
                    best = m;
                }
            }
            return best;
        }
        if (nameMatches.isEmpty()) {
            throw new NoSuchMethodException(
                    "Method '" + methodName + "' not found on " + clazz.getName());
        }
        StringBuilder sb = new StringBuilder();
        for (Method m : nameMatches) {
            if (sb.length() > 0) sb.append(", ");
            sb.append(m.getName()).append("(").append(m.getParameterTypes().length).append(" args)");
        }
        throw new NoSuchMethodException(
                "Method '" + methodName + "' with " + argCount + " args not found on "
                        + clazz.getName() + ". Available: " + sb);
    }

    private static int scoreOverload(Class<?>[] paramTypes, JSONArray args) {
        if (args == null) {
            return 0;
        }
        int score = 0;
        for (int i = 0; i < paramTypes.length && i < args.size(); i++) {
            Object val = args.get(i);
            Class<?> pt = paramTypes[i];
            if (val == null) {
                score += pt.isPrimitive() ? -10 : 1;
            } else if (val instanceof String) {
                score += (pt == String.class) ? 10 : (CharSequence.class.isAssignableFrom(pt) ? 5 : -2);
            } else if (val instanceof Boolean) {
                score += (pt == boolean.class || pt == Boolean.class) ? 10 : -5;
            } else if (val instanceof Number) {
                score += (Number.class.isAssignableFrom(pt) || (pt.isPrimitive() && pt != boolean.class)) ? 10 : -4;
            } else if (val instanceof JSONArray) {
                score += (pt.isArray() || List.class.isAssignableFrom(pt) || Set.class.isAssignableFrom(pt)) ? 10 : -4;
            } else if (val instanceof JSONObject) {
                score += (!pt.isPrimitive() && pt != String.class && !Number.class.isAssignableFrom(pt)) ? 8 : -5;
            }
        }
        return score;
    }

    private static Object buildCommonReq(
            ClassLoader cl,
            String reqClassName,
            String serviceName,
            String methodName,
            Object[] params
    ) throws Exception {
        Class<?> reqClass = Class.forName(reqClassName, true, cl);
        Object req = reqClass.getDeclaredConstructor().newInstance();

        setPropertyFlexibly(req, new String[]{"servicename", "serviceName"}, serviceName);
        setPropertyFlexibly(req, new String[]{"methodname", "methodName"}, methodName);
        setPropertyFlexibly(req, new String[]{"params", "parameters", "args"}, params);

        return req;
    }

    private static void setPropertyFlexibly(Object target, String[] candidateNames, Object value)
            throws Exception {
        Class<?> cls = target.getClass();
        for (String name : candidateNames) {
            String setter = "set" + Character.toUpperCase(name.charAt(0)) + name.substring(1);
            for (Method m : cls.getMethods()) {
                if (m.getName().equalsIgnoreCase(setter) && m.getParameterTypes().length == 1) {
                    if (value == null || m.getParameterTypes()[0].isAssignableFrom(value.getClass())) {
                        m.invoke(target, value);
                        return;
                    }
                }
            }
        }
        Class<?> cur = cls;
        while (cur != null && cur != Object.class) {
            for (Field f : cur.getDeclaredFields()) {
                for (String name : candidateNames) {
                    if (f.getName().equalsIgnoreCase(name)) {
                        f.setAccessible(true);
                        f.set(target, value);
                        return;
                    }
                }
            }
            cur = cur.getSuperclass();
        }
        throw new NoSuchFieldException(
                "Could not set any of " + Arrays.toString(candidateNames) + " on " + cls.getName());
    }

    private static byte[] serializeObject(Object obj) throws IOException {
        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        try (ObjectOutputStream oos = new ObjectOutputStream(baos)) {
            oos.writeObject(obj);
            oos.flush();
        }
        return baos.toByteArray();
    }

    static Object deserializeResponse(
            byte[] respBytes,
            boolean gzipResponse,
            final ClassLoader cl,
            final Set<String> allowedPackages
    ) throws IOException, ClassNotFoundException {
        PushbackInputStream pbis = new PushbackInputStream(new ByteArrayInputStream(respBytes), 2);
        InputStream stream = pbis;
        if (gzipResponse && respBytes.length >= 2) {
            byte[] magic = new byte[2];
            int n = pbis.read(magic);
            if (n > 0) {
                pbis.unread(magic, 0, n);
            }
            if (n == 2 && (magic[0] & 0xFF) == 0x1F && (magic[1] & 0xFF) == 0x8B) {
                stream = new GZIPInputStream(pbis);
            }
        }
        try (ObjectInputStream ois = new ClassLoaderObjectInputStream(stream, cl, allowedPackages)) {
            return ois.readObject();
        }
    }

    static boolean isDeserializationClassAllowed(String rawClassName, Set<String> allowedPackages) {
        if (rawClassName == null || rawClassName.isEmpty()) {
            return false;
        }
        // Unwrap array notation e.g. "[Ljava.lang.String;" or "[[I"
        String name = rawClassName;
        while (name.startsWith("[")) {
            name = name.substring(1);
        }
        if (name.length() == 1) {
            // Primitive array element type (B, C, D, F, I, J, S, Z)
            return true;
        }
        if (name.startsWith("L") && name.endsWith(";")) {
            name = name.substring(1, name.length() - 1);
        }

        for (String blocked : BLOCKED_DESER_PREFIXES) {
            if (name.equals(blocked) || name.startsWith(blocked)) {
                return false;
            }
        }
        for (String safe : SAFE_JDK_PREFIXES) {
            if (name.equals(safe) || name.startsWith(safe)) {
                return true;
            }
        }
        if (allowedPackages != null) {
            for (String pkg : allowedPackages) {
                if (pkg != null && !pkg.isEmpty()) {
                    if ("*".equals(pkg) || name.equals(pkg) || name.startsWith(pkg)) {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    private static Object normalizeResponseObject(Object respObj) {
        if (respObj == null) {
            return null;
        }
        String json = JSON.toJSONString(respObj, JSONWriter.Feature.ReferenceDetection);
        return JSON.parse(json);
    }

    private static Throwable extractRemoteException(Object respObj) {
        if (respObj == null) {
            return null;
        }
        if (respObj instanceof Throwable) {
            return (Throwable) respObj;
        }
        String[] getters = new String[]{"getException", "getThrowable", "getError"};
        for (String g : getters) {
            try {
                Method m = respObj.getClass().getMethod(g);
                Object v = m.invoke(respObj);
                if (v instanceof Throwable) {
                    return (Throwable) v;
                }
            } catch (Throwable ignored) {
            }
        }
        return null;
    }

    private static JSONArray parseParamsArray(Object raw) {
        if (raw == null) {
            return new JSONArray();
        }
        if (raw instanceof JSONArray) {
            return (JSONArray) raw;
        }
        String str = String.valueOf(raw).trim();
        if (str.isEmpty()) {
            return new JSONArray();
        }
        JSONArray arr = JSON.parseArray(str);
        if (arr == null) {
            throw new IllegalArgumentException("Field 'params' must be a valid JSON array");
        }
        return arr;
    }

    private static List<String> extractStringList(Object raw) {
        List<String> list = new ArrayList<String>();
        if (raw instanceof List) {
            for (Object item : (List<?>) raw) {
                if (item != null && !String.valueOf(item).trim().isEmpty()) {
                    list.add(String.valueOf(item).trim());
                }
            }
        } else if (raw instanceof String) {
            for (String line : ((String) raw).split("[\r\n,]+")) {
                if (!line.trim().isEmpty()) {
                    list.add(line.trim());
                }
            }
        }
        return list;
    }

    private static String readAllUtf8(InputStream is) throws IOException {
        return new String(readAllBytes(is), StandardCharsets.UTF_8);
    }

    private static byte[] readAllBytes(InputStream is) throws IOException {
        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = is.read(buf)) != -1) {
            baos.write(buf, 0, n);
        }
        return baos.toByteArray();
    }

    private static String trimToEmpty(String s) {
        return s == null ? "" : s.trim();
    }

    private static String formatThrowable(Throwable t) {
        StringBuilder sb = new StringBuilder();
        Throwable cur = t;
        int depth = 0;
        while (cur != null && depth < 5) {
            if (depth > 0) sb.append(" -> ");
            sb.append(cur.getClass().getSimpleName());
            if (cur.getMessage() != null && !cur.getMessage().isEmpty()) {
                sb.append(": ").append(cur.getMessage());
            }
            cur = cur.getCause();
            depth++;
        }
        return sb.toString();
    }

    /**
     * Hardened ObjectInputStream with strict allowlist + denylist deserialization guard
     * and ClassLoader-aware dynamic proxy resolution.
     */
    private static final class ClassLoaderObjectInputStream extends ObjectInputStream {
        private final ClassLoader classLoader;
        private final Set<String> allowedPackages;
        private int resolvedClassCount = 0;

        ClassLoaderObjectInputStream(
                InputStream in,
                ClassLoader classLoader,
                Set<String> allowedPackages
        ) throws IOException {
            super(in);
            this.classLoader = classLoader;
            this.allowedPackages = allowedPackages != null
                    ? allowedPackages
                    : Collections.<String>emptySet();
        }

        private void checkAllowed(String className) throws InvalidClassException {
            resolvedClassCount++;
            if (resolvedClassCount > MAX_DESER_CLASSES) {
                throw new InvalidClassException(
                        className, "Deserialization class count limit exceeded");
            }
            if (!isDeserializationClassAllowed(className, allowedPackages)) {
                throw new InvalidClassException(
                        className,
                        "Blocked untrusted class during Java RPC deserialization. "
                                + "Add its package prefix to payload.allowedPackages if legitimate.");
            }
        }

        @Override
        protected Class<?> resolveClass(ObjectStreamClass desc)
                throws IOException, ClassNotFoundException {
            String name = desc.getName();
            checkAllowed(name);
            try {
                return Class.forName(name, false, classLoader);
            } catch (ClassNotFoundException ex) {
                return super.resolveClass(desc);
            }
        }

        @Override
        protected Class<?> resolveProxyClass(String[] interfaces)
                throws IOException, ClassNotFoundException {
            Class<?>[] classObjs = new Class<?>[interfaces.length];
            for (int i = 0; i < interfaces.length; i++) {
                checkAllowed(interfaces[i]);
                try {
                    classObjs[i] = Class.forName(interfaces[i], false, classLoader);
                } catch (ClassNotFoundException ex) {
                    classObjs[i] = Class.forName(interfaces[i], false, JavaRpcExecutor.class.getClassLoader());
                }
            }
            return Proxy.getProxyClass(classLoader, classObjs);
        }
    }

    private static void runSelfTest() {
        Set<String> allowed = new HashSet<String>(Arrays.asList("com.example.rpc."));
        if (isDeserializationClassAllowed("org.apache.commons.collections.functors.InvokerTransformer", allowed)) {
            throw new AssertionError("Expected commons-collections gadget to be blocked");
        }
        if (isDeserializationClassAllowed("com.sun.org.apache.xalan.internal.xsltc.trax.TemplatesImpl", allowed)) {
            throw new AssertionError("Expected xalan gadget to be blocked");
        }
        if (isDeserializationClassAllowed("java.lang.ProcessBuilder", allowed)) {
            throw new AssertionError("Expected ProcessBuilder to be blocked");
        }
        if (!isDeserializationClassAllowed("java.util.HashMap", allowed)) {
            throw new AssertionError("Expected java.util.HashMap to be allowed");
        }
        if (!isDeserializationClassAllowed("[Ljava.lang.String;", allowed)) {
            throw new AssertionError("Expected String[] to be allowed");
        }
        if (!isDeserializationClassAllowed("com.example.rpc.OrderDTO", allowed)) {
            throw new AssertionError("Expected contract package class to be allowed");
        }
        try {
            byte[] safePayload = serializeObject(new LinkedHashMap<String, String>(
                    Collections.singletonMap("hello", "wepost")));
            Object roundtrip = deserializeResponse(
                    safePayload, true, JavaRpcExecutor.class.getClassLoader(), allowed);
            if (!(roundtrip instanceof Map) || !"wepost".equals(((Map<?, ?>) roundtrip).get("hello"))) {
                throw new AssertionError("Safe Map roundtrip failed");
            }
        } catch (Exception e) {
            throw new AssertionError("Self-test roundtrip threw: " + e, e);
        }
        System.out.println("JavaRpcExecutor self-test PASSED");
    }
}
